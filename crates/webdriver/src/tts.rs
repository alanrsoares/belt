//! Speech for narrated recordings: each caption's text becomes a WAV clip.
//!
//! Clips are cached by backend and text, so a re-run of an edited script
//! speaks only the captions that changed.

use crate::dsl::tokenize_line;
use local_common::{json::JsonValue, paths::tool_data_dir};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// yappr's headless server, which speaks the `ElevenLabs` API with Kokoro.
const YAPPR_URL: &str = "http://localhost:8000";
const YAPPR_VOICE: &str = "af_aoede";
const ELEVENLABS_URL: &str = "https://api.elevenlabs.io";
/// `ElevenLabs`' stock "Rachel" voice and its default model.
const ELEVENLABS_VOICE: &str = "21m00Tcm4TlvDq8ikWAM";
const ELEVENLABS_MODEL: &str = "eleven_multilingual_v2";
/// Raw 16-bit mono PCM at this rate: the one output with no decoder needed.
const PCM_RATE: u32 = 24_000;
/// Clips made by this process, so `--tts-refresh` remakes each one once.
static REFRESHED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// Clips made at once before a run; a local model gains little past this.
const PARALLEL: usize = 4;
/// `ElevenLabs`' smaller plans allow 2 requests at once; more get a 429.
/// `$ELEVENLABS_CONCURRENCY` raises it for a bigger plan.
const ELEVENLABS_PARALLEL: usize = 2;
/// The cache keeps the clips used most recently up to this size. A clip
/// this run used is never pruned, however big the run.
const CACHE_CAP_BYTES: u64 = 64 * 1024 * 1024;
/// A part file this old was left by a run that died mid-synthesis.
const STALE_PART: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq)]
pub enum Tts {
    /// A program run without a shell. `{out}` is the WAV path to write;
    /// `{text}` takes the text, else the text goes to stdin.
    Command(Vec<String>),
    /// `ElevenLabs`' `POST /v1/text-to-speech/{voice}` at `$ELEVENLABS_URL`,
    /// so any server with the same API works too.
    ElevenLabs {
        url: String,
        voice: String,
        model: String,
    },
}

/// A synthesized caption: the WAV file and how long it plays.
#[derive(Debug, Clone)]
pub struct Clip {
    pub path: PathBuf,
    pub secs: f64,
}

impl Tts {
    /// `say[:voice]`, `espeak[:voice]`, `yappr[:voice]`,
    /// `elevenlabs[:voice_id]`, or a command line with `{out}`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let (name, voice) = match spec.split_once(':') {
            Some((n, v)) if !v.is_empty() => (n, Some(v.to_string())),
            _ => (spec, None),
        };
        let with_voice = |mut argv: Vec<String>, flag: &str| {
            if let Some(v) = &voice {
                argv.splice(1..1, [flag.to_string(), v.clone()]);
            }
            Tts::Command(argv)
        };
        match name {
            "say" => Ok(with_voice(
                words("say --file-format=WAVE --data-format=LEI16@22050 -o {out} -f -"),
                "-v",
            )),
            "espeak" | "espeak-ng" => Ok(with_voice(words("espeak-ng --stdin -w {out}"), "-v")),
            "yappr" => Ok(Tts::ElevenLabs {
                url: env_or("ELEVENLABS_URL", YAPPR_URL),
                voice: voice.unwrap_or_else(|| YAPPR_VOICE.to_string()),
                // yappr ignores the model; it runs whatever engine it loaded.
                model: ELEVENLABS_MODEL.to_string(),
            }),
            "elevenlabs" => Ok(Tts::ElevenLabs {
                url: env_or("ELEVENLABS_URL", ELEVENLABS_URL),
                voice: voice.unwrap_or_else(|| ELEVENLABS_VOICE.to_string()),
                model: env_or("ELEVENLABS_MODEL", ELEVENLABS_MODEL),
            }),
            _ => {
                let argv = tokenize_line(spec)?;
                if !argv.iter().any(|a| a.contains("{out}")) {
                    return Err(format!(
                        "--tts '{spec}': use say, espeak, yappr, elevenlabs (each takes :voice), or a command with {{out}}"
                    ));
                }
                Ok(Tts::Command(argv))
            }
        }
    }

    /// `say` on macOS, `espeak-ng` elsewhere.
    pub fn default_backend() -> Self {
        let name = if cfg!(target_os = "macos") {
            "say"
        } else {
            "espeak"
        };
        #[expect(clippy::expect_used, reason = "`say` and `espeak` are built-in names")]
        Self::parse(name).expect("built-in backend parses")
    }

    /// The cached clip for `text`, made now if missing. `refresh` makes it
    /// again once per process: the cache cannot see a change behind the
    /// backend (yappr's engine). The old clip stays until the new one
    /// replaces it, so another run that holds its path can still read it.
    pub fn synth(&self, text: &str, refresh: bool) -> Result<Clip, String> {
        let path = cache_dir()?.join(self.file_name(text));
        let stale = refresh && !REFRESHED.lock().is_ok_and(|done| done.contains(&path));
        if !stale {
            if let Ok(secs) = fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| wav_secs(&b))
            {
                touch(&path);
                return Ok(Clip { path, secs });
            }
        }
        // Per process: two runs making the same clip must not share a part file.
        let part = path.with_extension(format!("{}.part.wav", std::process::id()));
        let made = match self {
            Tts::Command(argv) => run_command(argv, text, &part),
            Tts::ElevenLabs { url, voice, model } => {
                let key = std::env::var("ELEVENLABS_API_KEY").unwrap_or_default();
                let headers: Vec<String> = (!key.is_empty())
                    .then(|| format!("xi-api-key: {key}"))
                    .into_iter()
                    .collect();
                let body = format!(
                    "{{\"text\":{},\"model_id\":{}}}",
                    json_str(text),
                    json_str(model)
                );
                let endpoint = format!(
                    "{}/v1/text-to-speech/{voice}?output_format=pcm_{PCM_RATE}",
                    url.trim_end_matches('/')
                );
                post(&endpoint, &headers, &body, &part).and_then(|()| {
                    let pcm = fs::read(&part).map_err(|e| e.to_string())?;
                    fs::write(&part, pcm_wav(&pcm, PCM_RATE)).map_err(|e| e.to_string())
                })
            }
        };
        let secs = made
            .and_then(|()| fs::read(&part).map_err(|e| format!("speech produced no file: {e}")))
            .and_then(|b| wav_secs(&b));
        let secs = match secs {
            Ok(s) => s,
            Err(e) => {
                let _ = fs::remove_file(&part);
                return Err(format!("tts for {text:?}: {e}"));
            }
        };
        fs::rename(&part, &path)
            .map_err(|e| format!("failed to store '{}': {e}", path.display()))?;
        if let Ok(mut done) = REFRESHED.lock() {
            done.push(path.clone());
        }
        Ok(Clip { path, secs })
    }

    /// Make every clip up front, a few at a time, so no synthesis lands in
    /// the video and a broken backend fails before the browser starts.
    /// A failed clip does not stop the others, so one run caches every clip
    /// it can and the next run asks only for the rest.
    pub fn warm(&self, texts: &[String], refresh: bool) -> Result<(), String> {
        // Slack for coarse file times: a clip touched below still counts as used.
        let started = SystemTime::now() - Duration::from_secs(2);
        let mut unique: Vec<&String> = texts.iter().filter(|t| !t.is_empty()).collect();
        unique.sort();
        unique.dedup();
        let mut errors = Vec::new();
        for chunk in unique.chunks(self.parallel()) {
            std::thread::scope(|s| {
                let jobs: Vec<_> = chunk
                    .iter()
                    .map(|t| s.spawn(|| self.synth(t, refresh)))
                    .collect();
                for j in jobs {
                    if let Err(e) = j
                        .join()
                        .unwrap_or_else(|_| Err("tts thread panicked".to_string()))
                    {
                        errors.push(e);
                    }
                }
            });
        }
        if let Ok(dir) = cache_dir() {
            prune(&dir, CACHE_CAP_BYTES, started);
        }
        match errors.len() {
            0 => Ok(()),
            n => Err(format!(
                "{n} of {} clips failed (the rest are cached): {}",
                unique.len(),
                errors.join("; ")
            )),
        }
    }

    fn parallel(&self) -> usize {
        match self {
            Tts::Command(_) => PARALLEL,
            Tts::ElevenLabs { .. } => std::env::var("ELEVENLABS_CONCURRENCY")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|n| *n > 0)
                .unwrap_or(ELEVENLABS_PARALLEL),
        }
    }

    fn file_name(&self, text: &str) -> String {
        format!("{:016x}.wav", fnv1a(&self.key(text)))
    }

    fn key(&self, text: &str) -> String {
        match self {
            Tts::Command(argv) => format!("cmd\0{}\0{text}", argv.join("\0")),
            Tts::ElevenLabs { url, voice, model } => {
                format!("elevenlabs\0{url}\0{voice}\0{model}\0{text}")
            }
        }
    }
}

/// Mark a cached clip as used now, so pruning keeps it.
fn touch(path: &Path) {
    let _ = fs::File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(SystemTime::now()));
}

/// Delete the least recently used clips until the cache fits in `cap`
/// bytes, but never one used since `keep_since`. Part files a dead run left
/// go too. Best effort: a file another run removed first is skipped.
fn prune(dir: &Path, cap: u64, keep_since: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut clips = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        let modified = meta.modified().unwrap_or(now);
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".part.wav") {
            if now.duration_since(modified).unwrap_or_default() > STALE_PART {
                let _ = fs::remove_file(&path);
            }
        } else if name.ends_with(".wav") {
            clips.push((modified, meta.len(), path));
        }
    }
    clips.sort_by_key(|c| std::cmp::Reverse(c.0));
    let mut total = 0u64;
    for (modified, len, path) in clips {
        total = total.saturating_add(len);
        if total > cap && modified < keep_since {
            let _ = fs::remove_file(&path);
        }
    }
}

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

fn cache_dir() -> Result<PathBuf, String> {
    let dir = tool_data_dir("webdriver")
        .unwrap_or_else(std::env::temp_dir)
        .join("tts");
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
    Ok(dir)
}

/// Stable across builds, unlike `DefaultHasher`, so the cache survives upgrades.
fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// No shell: caption text can come from `--var`, so it must not be parsed.
fn run_command(argv: &[String], text: &str, out: &Path) -> Result<(), String> {
    let out = out.display().to_string();
    let takes_text = argv.iter().any(|a| a.contains("{text}"));
    let args: Vec<String> = argv
        .iter()
        .map(|a| a.replace("{out}", &out).replace("{text}", text))
        .collect();
    let (prog, rest) = args.split_first().ok_or("empty --tts command")?;
    let mut child = Command::new(prog)
        .args(rest)
        .stdin(if takes_text {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run '{prog}': {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A command that ignores stdin may exit first; its status decides.
        match stdin.write_all(text.as_bytes()) {
            Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
                return Err(format!("failed to write to '{prog}': {e}"));
            }
            _ => {}
        }
    }
    let o = child
        .wait_with_output()
        .map_err(|e| format!("failed to run '{prog}': {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "'{prog}' failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    Ok(())
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn json_str(s: &str) -> String {
    JsonValue::String(s.to_string()).to_json_string()
}

/// A value quoted for a curl config file.
fn curl_quote(s: &str) -> String {
    let mut q = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                q.push('\\');
                q.push(ch);
            }
            '\n' => q.push_str("\\n"),
            '\r' => q.push_str("\\r"),
            '\t' => q.push_str("\\t"),
            _ => q.push(ch),
        }
    }
    q.push('"');
    q
}

/// POST JSON `body` to `url` and write the reply to `out`, through curl for
/// HTTPS. curl retries a 429 or 5xx with backoff, honouring `Retry-After`. The config (and so any API key) goes over stdin, never argv.
fn post(url: &str, headers: &[String], body: &str, out: &Path) -> Result<(), String> {
    let body_file = out.with_extension("json");
    fs::write(&body_file, body)
        .map_err(|e| format!("failed to write '{}': {e}", body_file.display()))?;
    let mut cfg = format!(
        "url = {}\nheader = \"Content-Type: application/json\"\ndata-binary = {}\noutput = {}\n\
         silent\nshow-error\nfail-with-body\nmax-time = 300\n\
         retry = 5\nretry-max-time = 300\n",
        curl_quote(url),
        curl_quote(&format!("@{}", body_file.display())),
        curl_quote(&out.display().to_string()),
    );
    for h in headers {
        cfg.push_str(&format!("header = {}\n", curl_quote(h)));
    }
    let sent = (|| {
        let mut child = Command::new("curl")
            .args(["-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed to run curl: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(cfg.as_bytes())
                .map_err(|e| format!("failed to write to curl: {e}"))?;
        }
        child
            .wait_with_output()
            .map_err(|e| format!("failed to run curl: {e}"))
    })();
    let _ = fs::remove_file(&body_file);
    let o = sent?;
    if o.status.success() {
        return Ok(());
    }
    // With --fail-with-body the server's error is in `out`.
    let reply = fs::read(out).map_or_default(|b| String::from_utf8_lossy(&b).into_owned());
    Err(format!(
        "{url}: {} {}",
        String::from_utf8_lossy(&o.stderr).trim(),
        reply.chars().take(300).collect::<String>().trim()
    ))
}

/// Raw 16-bit little-endian mono PCM, wrapped in a WAV header.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a spoken caption is seconds of 16-bit audio, far below 4 GiB"
)]
fn pcm_wav(pcm: &[u8], rate: u32) -> Vec<u8> {
    let len = pcm.len() as u32;
    let mut b = Vec::with_capacity(44 + pcm.len());
    b.extend(b"RIFF");
    b.extend((36 + len).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes()); // PCM
    b.extend(1u16.to_le_bytes()); // mono
    b.extend(rate.to_le_bytes());
    b.extend((rate * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(len.to_le_bytes());
    b.extend(pcm);
    b
}

/// Play time of a RIFF/WAVE file: data bytes over bytes per second. A size
/// left unset by a streaming writer (0 or `u32::MAX`) runs to the file's end.
pub fn wav_secs(b: &[u8]) -> Result<f64, String> {
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".to_string());
    }
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (mut i, mut byte_rate) = (12, 0u32);
    while i + 8 <= b.len() {
        let size = u32_at(i + 4);
        match &b[i..i + 4] {
            b"fmt " if i + 20 <= b.len() => byte_rate = u32_at(i + 16),
            b"data" => {
                if byte_rate == 0 {
                    return Err("WAV data before its format".to_string());
                }
                let avail = u32::try_from(b.len() - i - 8).unwrap_or(u32::MAX);
                let size = if size == 0 || size == u32::MAX {
                    avail
                } else {
                    size.min(avail)
                };
                return Ok(f64::from(size) / f64::from(byte_rate));
            }
            _ => {}
        }
        // Chunks are padded to an even size.
        i += 8 + size as usize + (size as usize & 1);
    }
    Err("WAV file has no data".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(rate: u32, data: u32, declared: u32) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes()); // PCM
        b.extend(1u16.to_le_bytes()); // mono
        b.extend(rate.to_le_bytes());
        b.extend((rate * 2).to_le_bytes()); // 16-bit
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"LIST");
        b.extend(3u32.to_le_bytes());
        b.extend([0, 0, 0, 0]); // odd chunk + pad byte
        b.extend(b"data");
        b.extend(declared.to_le_bytes());
        b.extend(vec![0; data as usize]);
        b
    }

    #[test]
    fn prune_drops_the_oldest_clips_past_the_cap() {
        let dir = std::env::temp_dir().join(format!("belt-tts-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let now = SystemTime::now();
        let ago = |secs: u64| now - Duration::from_secs(secs);
        let file = |name: &str, at: SystemTime| {
            let path = dir.join(name);
            fs::write(&path, [0u8; 10]).unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(at)
                .unwrap();
        };
        file("new.wav", ago(10));
        file("mid.wav", ago(100));
        file("old.wav", ago(1_000));
        file("older.wav", ago(5_000));
        file("1.part.wav", ago(3 * 24 * 60 * 60));
        file("2.part.wav", ago(10));
        let left = || {
            let mut names: Vec<String> = fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        // 20 bytes fit the two newest; a live part file stays.
        prune(&dir, 20, ago(50));
        assert_eq!(left(), ["2.part.wav", "mid.wav", "new.wav"]);
        // Clips this run used stay even past the cap.
        prune(&dir, 5, ago(150));
        assert_eq!(left(), ["2.part.wav", "mid.wav", "new.wav"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wav_secs_reads_the_data_chunk() {
        assert_eq!(wav_secs(&wav(22050, 44100, 44100)), Ok(1.0));
        // A streaming writer's unset size runs to the end of the file.
        assert_eq!(wav_secs(&wav(24000, 24000, u32::MAX)), Ok(0.5));
        assert!(wav_secs(b"RIFF....AVI ").is_err());
    }

    #[test]
    fn pcm_wraps_into_a_wav_of_the_same_length() {
        assert_eq!(wav_secs(&pcm_wav(&[0; 48_000], 24_000)), Ok(1.0));
    }

    #[cfg(unix)]
    #[test]
    fn refresh_remakes_a_clip_once_per_process() {
        let src = std::env::temp_dir().join(format!("wd-tts-src-{}.wav", std::process::id()));
        let tts = Tts::Command(vec!["cp".into(), src.display().to_string(), "{out}".into()]);
        let text = format!("refresh test {}", std::process::id());
        let secs = |refresh| tts.synth(&text, refresh).unwrap().secs;

        // A clip an earlier run cached.
        let cached = cache_dir().unwrap().join(tts.file_name(&text));
        fs::write(&cached, pcm_wav(&[0; 48_000], 24_000)).unwrap();
        fs::write(&src, pcm_wav(&[0; 24_000], 24_000)).unwrap();
        assert_eq!(secs(false), 1.0, "cached");
        assert_eq!(secs(true), 0.5, "remade");
        fs::write(&src, pcm_wav(&[0; 48_000], 24_000)).unwrap();
        assert_eq!(secs(true), 0.5, "remade only once");

        let _ = fs::remove_file(cached);
        let _ = fs::remove_file(src);
    }

    #[test]
    fn curl_config_values_cannot_break_out_of_quotes() {
        assert_eq!(curl_quote("a\"b\\c\nurl = x"), "\"a\\\"b\\\\c\\nurl = x\"");
    }

    #[test]
    fn parse_names_and_commands() {
        assert!(matches!(
            Tts::parse("elevenlabs").unwrap(),
            Tts::ElevenLabs { voice, .. } if voice == ELEVENLABS_VOICE
        ));
        let Tts::Command(say) = Tts::parse("say:Samantha").unwrap() else {
            panic!()
        };
        assert_eq!(&say[..3], ["say", "-v", "Samantha"]);
        assert!(matches!(
            Tts::parse("yappr:af_sky").unwrap(),
            Tts::ElevenLabs { url, voice, .. } if voice == "af_sky" && url == env_or("ELEVENLABS_URL", YAPPR_URL)
        ));
        assert_eq!(
            Tts::parse("piper --output_file {out}").unwrap(),
            Tts::Command(words("piper --output_file {out}"))
        );
        assert!(Tts::parse("piper").is_err());
    }

    #[test]
    fn command_text_is_one_argument_not_shell() {
        let out = std::env::temp_dir().join(format!("wd-tts-{}.txt", std::process::id()));
        let argv = vec![
            "sh".into(),
            "-c".into(),
            "printf %s \"$0\" > \"$1\"".into(),
            "{text}".into(),
            "{out}".into(),
        ];
        run_command(&argv, "a; rm -rf / $(x)", &out).unwrap();
        assert_eq!(fs::read_to_string(&out).unwrap(), "a; rm -rf / $(x)");
        let _ = fs::remove_file(out);
    }
}
