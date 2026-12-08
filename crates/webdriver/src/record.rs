//! Screencast frames to disk, then (when ffmpeg is on PATH) to a video file.
//!
//! Chrome only emits a frame when the page repaints, so each frame keeps its
//! own timestamp and the ffconcat list gives it an exact on-screen duration.
//! A static page costs one frame however long it sits there.

use local_common::json::{self, JsonValue};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Output frame rate. It matches the image demuxer's 1/25 timebase, so the
/// grid-aligned durations below survive ffmpeg without rounding drift.
const FPS: f64 = 25.0;
/// GIF frame rate: half the video rate keeps the file small.
const GIF_FPS: f64 = 12.0;

/// A caption shown during the recording, in real (wall-clock) seconds. Times
/// map to the video clock only in `finish`, once every speed change is known.
#[derive(Debug)]
struct Cue {
    start: f64,
    /// When a timed caption hides itself; `None` runs to the next cue.
    end: Option<f64>,
    text: String,
    /// Narration for this caption, mixed in at its start.
    audio: Option<PathBuf>,
}

#[derive(Debug)]
pub struct Recorder {
    out: String,
    dir: PathBuf,
    /// Real time of each stored frame. Mapped through the clock in `finish`,
    /// so a cut that lands after the frame arrived still drops it.
    stamps: Vec<f64>,
    /// `(real, video, speed)`: from real time `real` on, the video's clock
    /// runs at `speed`. All kept, since a frame can arrive after a later change.
    segments: Vec<(f64, f64, f64)>,
    cues: Vec<Cue>,
    /// Scene titles, in real time. When any exist they are the chapters,
    /// and captions stay subtitles only.
    chapters: Vec<(f64, String)>,
    /// libx264 CRF for an mp4 or mov. `None` uses [`DEFAULT_CRF`].
    crf: Option<u8>,
    /// Audio looped under the narration for the whole video.
    music: Option<PathBuf>,
    /// Real time a `record drop` opened. The next record step closes it.
    drop_from: Option<f64>,
    /// First frame that could not be stored; `finish` reports it.
    error: Option<String>,
}

/// Screen-recording default: a step sharper than ffmpeg's crf 23, so held
/// UI type survives the first encode.
const DEFAULT_CRF: u8 = 18;
/// Music gain under the narration: about -14 dB, so speech stays clear.
const MUSIC_VOLUME: f64 = 0.2;
/// Seconds the music fades in at the start and out at the end.
const MUSIC_FADE: f64 = 1.5;

/// How a recording ended: the file or frames directory, and whether it fell
/// short of a video (no ffmpeg, or an extension ffmpeg was not asked to make).
#[derive(Debug)]
pub struct Finished {
    pub path: String,
    pub encoded: bool,
    /// The captions as `WebVTT`, when any caption showed.
    pub subtitles: Option<String>,
    /// Something the output lacks, e.g. narration a GIF cannot carry.
    pub notes: Vec<String>,
}

impl Recorder {
    pub fn start(out: &str) -> Result<Self, String> {
        Self::start_in(PathBuf::from(format!("{out}.frames")), out)
    }

    /// Record into `dir`, emptied first; `out` names the video for `finish`.
    pub fn start_in(dir: PathBuf, out: &str) -> Result<Self, String> {
        // Absolute: the concat list may sit in another folder than the frames.
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        // Frames from an earlier run would otherwise mix into this one.
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
        Ok(Self {
            out: out.to_string(),
            dir,
            stamps: Vec::new(),
            segments: vec![(0.0, 0.0, 1.0)],
            cues: Vec::new(),
            chapters: Vec::new(),
            crf: None,
            music: None,
            drop_from: None,
            error: None,
        })
    }

    /// Ask for this libx264 CRF on an mp4 or mov. Other containers ignore it
    /// until `finish`, which rejects an explicit value they cannot apply.
    pub fn set_crf(&mut self, crf: u8) {
        self.crf = Some(crf);
    }

    /// Loop `path` under the narration when the video is encoded.
    pub fn set_music(&mut self, path: &str) -> Result<(), String> {
        self.music = Some(music_file(path)?);
        Ok(())
    }

    /// Omit real time from `at` until [`Self::end_drop`].
    pub fn begin_drop(&mut self, at: f64) {
        self.end_drop(at);
        self.drop_from = Some(at);
    }

    /// Close an open drop, leaving `from`..`at` out of the video.
    pub fn end_drop(&mut self, at: f64) {
        if let Some(from) = self.drop_from.take() {
            self.cut(from, at);
        }
    }

    /// Real time `t` on the video's clock.
    fn at(&self, t: f64) -> f64 {
        let (real, video, speed) =
            self.segments[self.segments.iter().rposition(|s| s.0 <= t).unwrap_or(0)];
        video + (t - real) / speed
    }

    /// From real time `at` on, play the video at `factor` times real speed.
    pub fn set_speed(&mut self, at: f64, factor: f64) {
        self.segments.push((at, self.at(at), factor));
    }

    pub fn set_speed_now(&mut self, factor: f64) {
        self.set_speed(now_secs(), factor);
    }

    /// The speed the video plays at from now on.
    pub fn speed(&self) -> f64 {
        self.segments.last().map_or(1.0, |s| s.2)
    }

    /// Leave real time `from`..now out of the video, e.g. a speech synthesis
    /// that froze the page: the clock stops, then runs on at the old speed.
    pub fn cut(&mut self, from: f64, to: f64) {
        let speed = self.speed();
        self.set_speed(from, f64::INFINITY);
        self.set_speed(to, speed);
    }

    /// A scene title. Once any scene is marked, chapters come from these
    /// instead of from captions.
    pub fn chapter(&mut self, at: f64, title: &str) {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if !title.is_empty() {
            self.chapters.push((at, title));
        }
    }

    /// Show `text` from real time `at` (empty: clear), until `until` or the
    /// next cue. The cue still showing ends here.
    pub fn cue(&mut self, at: f64, text: &str, until: Option<f64>, audio: Option<PathBuf>) {
        if let Some(last) = self.cues.last_mut() {
            if last.end.is_none_or(|e| e > at) {
                last.end = Some(at);
            }
        }
        if !text.is_empty() {
            self.cues.push(Cue {
                start: at,
                end: until,
                text: text.to_string(),
                audio,
            });
        }
    }

    pub fn frame_count(&self) -> usize {
        self.stamps.len()
    }

    /// Store a frame. A failure is kept for `finish` rather than returned,
    /// because frames arrive inside unrelated commands that must not fail.
    pub fn add(&mut self, timestamp: f64, jpeg: Result<Vec<u8>, String>) {
        let path = self.dir.join(frame_name(self.stamps.len()));
        let stored = jpeg.and_then(|jpeg| {
            fs::write(&path, jpeg).map_err(|e| format!("failed to write '{}': {e}", path.display()))
        });
        match stored {
            Ok(()) => self.stamps.push(timestamp),
            Err(e) => {
                self.error.get_or_insert(e);
            }
        }
    }

    fn segment_of(&self, t: f64) -> usize {
        self.segments.iter().rposition(|s| s.0 <= t).unwrap_or(0)
    }

    /// A frame whose real time sits inside a cut. The resumed segment starts
    /// at the cut's end, so a frame there is kept.
    fn inside_cut(&self, t: f64) -> bool {
        self.segments[self.segment_of(t)].2.is_infinite()
    }

    /// Kept frames as `(file index, video time)`. A frame captured inside a
    /// cut is left out, except the cut's last one: it is the screen when the
    /// video resumes, and a still page sends no newer frame (a scene card's
    /// title, drawn just before its load is cut).
    fn kept_frames(&self) -> Vec<(usize, f64)> {
        self.stamps
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                !self.inside_cut(**t)
                    || self
                        .stamps
                        .get(i + 1)
                        .is_none_or(|next| self.segment_of(*next) != self.segment_of(**t))
            })
            .map(|(i, t)| (i, self.at(*t)))
            .collect()
    }

    /// Video time of the first kept frame. Cue and chapter times are relative to it.
    fn origin(&self) -> f64 {
        self.kept_frames().first().map_or(0.0, |(_, t)| *t)
    }

    /// Drop a recording that never started.
    pub fn discard(self) {
        let _ = fs::remove_dir_all(&self.dir);
    }

    /// Cues as `(start, end)` seconds into the video, clamped to `len`.
    /// A cue that shows for no video time (cut, or past the end) is dropped.
    fn timed_cues(&self, end_real: f64, len: f64) -> Vec<(f64, f64, &Cue)> {
        let t0 = self.origin();
        let video = |t: f64| (self.at(t) - t0).clamp(0.0, len);
        self.cues
            .iter()
            .map(|c| (video(c.start), video(c.end.unwrap_or(end_real)), c))
            .filter(|(s, e, _)| e > s)
            .collect()
    }

    /// The recording as a [`Take`]: kept frames with their video durations,
    /// and cues and chapters on the video clock. Nothing is encoded.
    pub fn seal(self) -> Result<Take, String> {
        if let Some(e) = self.error {
            return Err(format!(
                "recording dropped a frame (frames kept in '{}'): {e}",
                self.dir.display()
            ));
        }
        let now = now_secs();
        let frames = self.kept_frames();
        if frames.is_empty() {
            let _ = fs::remove_dir_all(&self.dir);
            return Err("recording captured no frames".to_string());
        }
        let times: Vec<f64> = frames.iter().map(|(_, t)| *t).collect();
        let end = self.at(now);
        let len = grid_len(&times, end);
        let entries = concat_entries(&frames, end)
            .into_iter()
            .map(|(i, d)| (frame_name(i), d))
            .collect();
        let cues = self
            .timed_cues(now, len)
            .into_iter()
            .map(|(start, end, c)| TakeCue {
                start,
                end,
                text: c.text.clone(),
                audio: c.audio.clone(),
            })
            .collect();
        let t0 = self.origin();
        let chapters = self
            .chapters
            .iter()
            .map(|(t, title)| ((self.at(*t) - t0).clamp(0.0, len), title.clone()))
            .collect();
        Ok(Take {
            dir: self.dir,
            entries,
            len,
            cues,
            chapters,
        })
    }

    pub fn finish(self) -> Result<Finished, String> {
        let out = self.out.clone();
        let crf = self.crf;
        let music = self.music.clone();
        let take = self.seal()?;
        let done = encode(&out, &take.dir, &take.absolute(), crf, music.as_deref())?;
        if done.encoded {
            let _ = fs::remove_dir_all(&take.dir);
        }
        Ok(done)
    }
}

/// A sealed recording: frame files in `dir` with the seconds each shows,
/// and captions and chapters in seconds from its start.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    pub dir: PathBuf,
    /// `(file, seconds)`. A file name inside `dir`, or an absolute path.
    pub entries: Vec<(String, f64)>,
    pub len: f64,
    pub cues: Vec<TakeCue>,
    pub chapters: Vec<(f64, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TakeCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub audio: Option<PathBuf>,
}

impl Take {
    /// The same take with every frame as an absolute path.
    fn absolute(&self) -> Take {
        let mut t = self.clone();
        for (file, _) in &mut t.entries {
            *file = self.dir.join(&*file).display().to_string();
        }
        t
    }

    fn file(&self, entry: Option<&(String, f64)>) -> Option<PathBuf> {
        entry.map(|(f, _)| self.dir.join(f))
    }

    pub fn first_frame(&self) -> Option<PathBuf> {
        self.file(self.entries.first())
    }

    pub fn last_frame(&self) -> Option<PathBuf> {
        self.file(self.entries.last())
    }

    /// `take.json` in `dir`, with `hash` naming what made it.
    pub fn save(&self, hash: &str) -> Result<(), String> {
        let num = JsonValue::Number;
        let text = |s: &str| JsonValue::String(s.to_string());
        let obj = |pairs: Vec<(&str, JsonValue)>| {
            JsonValue::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
        };
        let doc = obj(vec![
            ("hash", text(hash)),
            ("len", num(self.len)),
            (
                "entries",
                JsonValue::Array(
                    self.entries
                        .iter()
                        .map(|(f, d)| JsonValue::Array(vec![text(f), num(*d)]))
                        .collect(),
                ),
            ),
            (
                "cues",
                JsonValue::Array(
                    self.cues
                        .iter()
                        .map(|c| {
                            obj(vec![
                                ("start", num(c.start)),
                                ("end", num(c.end)),
                                ("text", text(&c.text)),
                                (
                                    "audio",
                                    c.audio.as_ref().map_or(JsonValue::Null, |a| {
                                        text(&a.display().to_string())
                                    }),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "chapters",
                JsonValue::Array(
                    self.chapters
                        .iter()
                        .map(|(t, title)| JsonValue::Array(vec![num(*t), text(title)]))
                        .collect(),
                ),
            ),
        ]);
        let path = self.dir.join("take.json");
        fs::write(&path, doc.to_json_string())
            .map_err(|e| format!("failed to write '{}': {e}", path.display()))
    }

    /// The take saved in `dir` by [`Take::save`], if its hash is `hash` and
    /// every frame is still there.
    pub fn load(dir: &Path, hash: &str) -> Option<Take> {
        let doc = json::parse(&fs::read_to_string(dir.join("take.json")).ok()?).ok()?;
        if doc.get("hash")?.as_str()? != hash {
            return None;
        }
        let pair = |v: &JsonValue| {
            let a = v.as_array()?;
            Some((a.first()?.clone(), a.get(1)?.clone()))
        };
        let mut entries = Vec::new();
        for e in doc.get("entries")?.as_array()? {
            let (f, d) = pair(e)?;
            entries.push((f.as_str()?.to_string(), d.as_f64()?));
        }
        let mut cues = Vec::new();
        for c in doc.get("cues")?.as_array()? {
            cues.push(TakeCue {
                start: c.get("start")?.as_f64()?,
                end: c.get("end")?.as_f64()?,
                text: c.get("text")?.as_str()?.to_string(),
                audio: c.get("audio").and_then(|a| a.as_str()).map(PathBuf::from),
            });
        }
        let mut chapters = Vec::new();
        for c in doc.get("chapters")?.as_array()? {
            let (t, title) = pair(c)?;
            chapters.push((t.as_f64()?, title.as_str()?.to_string()));
        }
        let take = Take {
            dir: dir.to_path_buf(),
            entries,
            len: doc.get("len")?.as_f64()?,
            cues,
            chapters,
        };
        let complete = !take.entries.is_empty()
            && take.entries.iter().all(|(f, _)| dir.join(f).is_file())
            && take
                .cues
                .iter()
                .all(|c| c.audio.as_ref().is_none_or(|a| a.is_file()));
        complete.then_some(take)
    }
}

/// A transition clip from frame `from` to frame `to`: the two stills
/// through ffmpeg's `xfade`, as frames in `root/bridges/<key>/`. The first
/// transition ffmpeg knows wins (`reveal*` is new in ffmpeg 7). Cached by
/// both frames' bytes, the transitions and the length.
pub fn bridge(
    root: &Path,
    from: &Path,
    to: &Path,
    transitions: &[&str],
    secs: f64,
) -> Result<Take, String> {
    let read = |p: &Path| fs::read(p).map_err(|e| format!("failed to read '{}': {e}", p.display()));
    let mut key = read(from)?;
    key.extend(read(to)?);
    key.extend(format!("{transitions:?}{secs}yuvj420p").bytes());
    let dir = root.join("bridges").join(format!("{:016x}", fnv1a(&key)));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a bridge lasts a few seconds; `as` maps a negative length to 0"
    )]
    let n = ((secs * FPS).round() as usize).max(1);
    let take = |dir: PathBuf| Take {
        entries: (0..n).map(|i| (frame_name(i), 1.0 / FPS)).collect(),
        len: n as f64 / FPS,
        cues: Vec::new(),
        chapters: Vec::new(),
        dir,
    };
    if (0..n).all(|i| dir.join(frame_name(i)).is_file()) {
        return Ok(take(dir));
    }
    let part = dir.with_extension("part");
    let _ = fs::remove_dir_all(&part);
    fs::create_dir_all(&part).map_err(|e| format!("failed to create '{}': {e}", part.display()))?;
    let mut last = String::new();
    for t in transitions {
        let input = format!("{:.2}", secs + 0.2);
        let out = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error"])
            .args(["-loop", "1", "-framerate", "25", "-t", &input, "-i"])
            .arg(from)
            .args(["-loop", "1", "-framerate", "25", "-t", &input, "-i"])
            .arg(to)
            .args([
                "-filter_complex",
                // The end frame takes the start frame's size, should a take
                // have changed the viewport. Chrome's frames are 4:2:0, and
                // ffmpeg's concat demuxer mistimes a list that mixes formats.
                &format!("[1:v][0:v]scale2ref[b][a];[a][b]xfade=transition={t}:duration={secs:.3}:offset=0,format=yuvj420p"),
                "-frames:v",
                &n.to_string(),
                "-q:v",
                "2",
                "-start_number",
                "0",
            ])
            .arg(part.join("%06d.jpg"))
            .output()
            .map_err(|e| format!("failed to run ffmpeg: {e}"))?;
        if out.status.success() {
            let _ = fs::remove_dir_all(&dir);
            fs::rename(&part, &dir)
                .map_err(|e| format!("failed to store '{}': {e}", dir.display()))?;
            return Ok(take(dir));
        }
        last = String::from_utf8_lossy(&out.stderr).trim().to_string();
    }
    let _ = fs::remove_dir_all(&part);
    Err(format!("ffmpeg could not draw the transition: {last}"))
}

/// One piece of a joined video: a take, or the bridge into the next one.
#[derive(Debug)]
pub struct Part {
    pub take: Take,
    pub bridge: bool,
}

/// Lay `parts` end to end and encode them to `out`, with each take's
/// captions and chapters moved to where it starts. A take's chapter at its
/// very start moves back to the start of the bridge into it, as a live
/// scene's chapter starts with its transition.
pub fn join(
    out: &str,
    root: &Path,
    parts: &[Part],
    crf: Option<u8>,
    music: Option<&Path>,
) -> Result<Finished, String> {
    encode(out, root, &lay_out(root, parts), crf, music)
}

/// `path` as an absolute path to a file that exists, checked before any
/// recording: a typo should not cost a whole take.
pub fn music_file(path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    if !p.is_file() {
        return Err(format!("music '{path}' is not a file"));
    }
    Ok(std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))
}

/// `parts` as one take on one clock, for [`join`].
fn lay_out(root: &Path, parts: &[Part]) -> Take {
    let mut all = Take {
        dir: root.to_path_buf(),
        entries: Vec::new(),
        len: 0.0,
        cues: Vec::new(),
        chapters: Vec::new(),
    };
    let mut bridge_at = None;
    for part in parts {
        let at = all.len;
        let take = part.take.absolute();
        all.entries.extend(take.entries);
        for c in take.cues {
            all.cues.push(TakeCue {
                start: c.start + at,
                end: c.end + at,
                ..c
            });
        }
        for (k, (t, title)) in take.chapters.into_iter().enumerate() {
            // Only the opening chapter: a second one keeps its own offset.
            let moved = match bridge_at {
                Some(b) if k == 0 && t < 1.0 / FPS => b,
                _ => t + at,
            };
            all.chapters.push((moved, title));
        }
        bridge_at = part.bridge.then_some(at);
        all.len += take.len;
    }
    all
}

/// 64-bit FNV-1a: stable across builds, so a cache key survives upgrades.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Encode `take` (frames as absolute paths) to `out`: video, narration,
/// subtitles and chapters. The concat list and metadata go in `work`. With
/// no ffmpeg or no video extension, the frames stay and `path` is `work`.
fn encode(
    out: &str,
    work: &Path,
    take: &Take,
    crf: Option<u8>,
    music: Option<&Path>,
) -> Result<Finished, String> {
    let list = work.join("frames.ffconcat");
    fs::write(&list, ffconcat(&relative_to(work, &take.entries)?))
        .map_err(|e| format!("failed to write '{}': {e}", list.display()))?;
    let len = take.len;
    let cues: Vec<(f64, f64, &TakeCue)> = take.cues.iter().map(|c| (c.start, c.end, c)).collect();
    let vtt = Path::new(out).with_extension("vtt");
    let subtitles = if cues.is_empty() {
        None
    } else {
        fs::write(&vtt, webvtt(&cues))
            .map_err(|e| format!("failed to write '{}': {e}", vtt.display()))?;
        Some(vtt.display().to_string())
    };
    // A caption-free take replaces the old one's subtitles too, once it succeeds.
    let drop_stale_vtt = || {
        if subtitles.is_none() {
            let _ = fs::remove_file(&vtt);
        }
    };
    let narrated: Vec<(f64, &Path)> = cues
        .iter()
        .filter_map(|(s, _, c)| Some((*s, c.audio.as_deref()?)))
        .collect();

    let mut notes = Vec::new();
    let frames = |notes: Vec<String>| Finished {
        path: work.display().to_string(),
        encoded: false,
        subtitles: subtitles.clone(),
        notes,
    };
    let Some(ext) = video_ext(out) else {
        if !narrated.is_empty() {
            notes.push("narration not mixed: frames only".to_string());
        }
        if music.is_some() {
            notes.push("music not mixed: frames only".to_string());
        }
        drop_stale_vtt();
        return Ok(frames(notes));
    };
    let gif = ext == "gif";

    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-y",
        "-loglevel",
        "error",
        "-f",
        "concat",
        "-safe",
        "0",
        "-i",
    ])
    .arg(&list);
    let mut graph = video_filter(ext);
    let mut inputs = 1;
    let mut maps = vec!["[v]".to_string()];
    if gif {
        if !narrated.is_empty() {
            notes.push("a GIF has no sound: narration dropped".to_string());
        }
        if music.is_some() {
            notes.push("a GIF has no sound: music dropped".to_string());
        }
    } else if !narrated.is_empty() || music.is_some() {
        let mut mix = String::new();
        if let Some(bed) = music {
            // Looped without end; `-t` below cuts it at the video's length.
            cmd.args(["-stream_loop", "-1", "-i"]).arg(bed);
            graph.push_str(&music_filter(inputs, len));
            mix.push_str("[bed]");
            inputs += 1;
        }
        for (i, (at, wav)) in narrated.iter().enumerate() {
            cmd.arg("-i").arg(wav);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a cue time is non-negative seconds into the video"
            )]
            let ms = (at * 1000.0).round() as u64;
            graph.push_str(&format!(";[{inputs}:a]adelay={ms}:all=1[a{i}]"));
            mix.push_str(&format!("[a{i}]"));
            inputs += 1;
        }
        graph.push_str(&format!(
            ";{mix}amix=inputs={}:normalize=0[aud]",
            narrated.len() + usize::from(music.is_some())
        ));
        maps.push("[aud]".to_string());
    }
    // Soft subtitles and chapters, for containers that carry them.
    if let (Some(vtt), false) = (&subtitles, gif) {
        cmd.arg("-i").arg(vtt);
        maps.push(format!("{inputs}:s"));
        inputs += 1;
    }
    let marks: Vec<(f64, String)> = if take.chapters.is_empty() {
        cues.iter().map(|(s, _, c)| (*s, c.text.clone())).collect()
    } else {
        take.chapters.clone()
    };
    let chapters = matches!(ext, "mp4" | "mov" | "mkv") && !marks.is_empty();
    if chapters {
        let meta = work.join("chapters.ffmeta");
        fs::write(&meta, ffmetadata(&marks, len))
            .map_err(|e| format!("failed to write '{}': {e}", meta.display()))?;
        cmd.args(["-f", "ffmetadata", "-i"]).arg(&meta);
        cmd.args(["-map_chapters", &inputs.to_string()]);
    }
    cmd.args(["-filter_complex", &graph]);
    for m in &maps {
        cmd.args(["-map", m]);
    }
    if crf.is_some() && !matches!(ext, "mp4" | "mov") {
        return Err("crf applies to an mp4 or mov recording".to_string());
    }
    cmd.args(codecs(ext, crf));
    // ffmpeg gives the final list entry the previous entry's duration, so
    // trim to the true length; this also stops a long last narration.
    cmd.args(["-t", &format!("{len:.2}")]).arg(out);

    match cmd.output() {
        Ok(o) if o.status.success() => {
            drop_stale_vtt();
            Ok(Finished {
                path: out.to_string(),
                encoded: true,
                subtitles,
                notes,
            })
        }
        Ok(o) => Err(format!(
            "ffmpeg failed (frames kept in '{}'): {}",
            work.display(),
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !narrated.is_empty() {
                notes.push("narration not mixed: no ffmpeg".to_string());
            }
            if music.is_some() {
                notes.push("music not mixed: no ffmpeg".to_string());
            }
            drop_stale_vtt();
            Ok(frames(notes))
        }
        Err(e) => Err(format!("failed to run ffmpeg: {e}")),
    }
}

/// The video chain, ending in `[v]`. The fps filter makes CFR on any ffmpeg.
/// Input `input` as a quiet bed `[bed]` that fades in, and fades out at `len`.
fn music_filter(input: usize, len: f64) -> String {
    let out_at = (len - MUSIC_FADE).max(0.0);
    format!(
        ";[{input}:a]volume={MUSIC_VOLUME},afade=t=in:d={MUSIC_FADE},\
         afade=t=out:st={out_at:.2}:d={MUSIC_FADE}[bed]"
    )
}

fn video_filter(ext: &str) -> String {
    match ext {
        // A palette made from this video, not ffmpeg's generic 256 colours.
        "gif" => format!("[0:v]fps={GIF_FPS},split[g0][g1];[g0]palettegen[p];[g1][p]paletteuse[v]"),
        // x264 (mp4, mov, and mkv's default) needs even dimensions.
        _ => format!("[0:v]fps={FPS},pad=ceil(iw/2)*2:ceil(ih/2)*2[v]"),
    }
}

/// Codecs per container. An mp4 or mov is libx264 at `crf` (default
/// [`DEFAULT_CRF`]) on this first encode. yuv420p keeps it playable everywhere.
fn codecs(ext: &str, crf: Option<u8>) -> Vec<String> {
    match ext {
        "mp4" | "mov" => vec![
            "-c:v".into(),
            "libx264".into(),
            "-crf".into(),
            crf.unwrap_or(DEFAULT_CRF).to_string(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-c:a".into(),
            "aac".into(),
            "-c:s".into(),
            "mov_text".into(),
        ],
        "webm" => ["-c:a", "libopus", "-c:s", "webvtt"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        "mkv" => ["-c:a", "aac", "-c:s", "srt"]
            .into_iter()
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

fn webvtt(cues: &[(f64, f64, &TakeCue)]) -> String {
    let mut s = String::from("WEBVTT\n");
    for (start, end, c) in cues {
        // A blank line ends a cue and `-->` starts one; `&` and `<` are markup.
        let text = c
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace("-->", "→");
        s.push_str(&format!(
            "\n{} --> {}\n{text}\n",
            vtt_time(*start),
            vtt_time(*end)
        ));
    }
    s
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a cue time is non-negative seconds into the video"
)]
fn vtt_time(t: f64) -> String {
    let ms = (t * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// One chapter per mark, each running to the next one (or the end).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "chapter marks are non-negative seconds into the video"
)]
fn ffmetadata(marks: &[(f64, String)], len: f64) -> String {
    let mut s = String::from(";FFMETADATA1\n");
    for (i, (start, text)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(len, |n| n.0);
        let title: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .flat_map(|ch| {
                let esc = matches!(ch, '=' | ';' | '#' | '\\').then_some('\\');
                esc.into_iter().chain([ch])
            })
            .collect();
        s.push_str(&format!(
            "\n[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={title}\n",
            (start * 1000.0).round() as u64,
            (end * 1000.0).round() as u64
        ));
    }
    s
}

fn frame_name(i: usize) -> String {
    format!("{i:06}.jpg")
}

fn video_ext(path: &str) -> Option<&str> {
    let ext = path.rsplit_once('.')?.1;
    matches!(ext, "mp4" | "mov" | "webm" | "gif" | "mkv").then_some(ext)
}

pub fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a frame index within one recording fits i64"
)]
fn ticker(stamps: &[f64], end: f64) -> impl Fn(f64) -> i64 {
    let t0 = stamps.first().copied().unwrap_or(end);
    move |t| ((t - t0) * FPS).round() as i64
}

/// Seconds the list covers: first frame to `end`, on the FPS grid.
fn grid_len(stamps: &[f64], end: f64) -> f64 {
    let tick = ticker(stamps, end);
    // Matches `concat_list`, which always gives the last frame a tick.
    let last = stamps.last().map_or(0, |t| tick(*t) + 1);
    tick(end).max(last) as f64 / FPS
}

/// Each frame shows until the next one, the last until `end`, as
/// `(file index, seconds)`. Times snap to the FPS grid from absolute time
/// (no drift), and a frame that owns no tick is dropped.
fn concat_entries(frames: &[(usize, f64)], end: f64) -> Vec<(usize, f64)> {
    let stamps: Vec<f64> = frames.iter().map(|(_, t)| *t).collect();
    let tick = ticker(&stamps, end);
    let mut out = Vec::new();
    for (n, (file, t)) in frames.iter().enumerate() {
        let next = frames.get(n + 1).map_or(end, |(_, t)| *t);
        let mut ticks = tick(next) - tick(*t);
        if n + 1 == frames.len() {
            // No later frame replaces the last one, so it always gets a tick.
            ticks = ticks.max(1);
        }
        if ticks > 0 {
            out.push((*file, ticks as f64 / FPS));
        }
    }
    out
}

/// `entries` relative to `work`, where the list goes, when they sit in it:
/// a directive is one line, and an absolute path takes in the working
/// directory, line breaks and all.
fn relative_to(work: &Path, entries: &[(String, f64)]) -> Result<Vec<(String, f64)>, String> {
    let entries: Vec<(String, f64)> = entries
        .iter()
        .map(|(f, d)| {
            let rel = Path::new(f).strip_prefix(work).ok();
            (
                rel.map_or_else(|| f.clone(), |r| r.display().to_string()),
                *d,
            )
        })
        .collect();
    match entries.iter().find(|(f, _)| f.contains(['\n', '\r'])) {
        Some((f, _)) => Err(format!(
            "frame path {f:?} has a line break, which ffmpeg's concat list cannot hold"
        )),
        None => Ok(entries),
    }
}

/// An ffconcat list. The trailing repeat makes ffmpeg show the last frame
/// at all. Paths may be absolute; a `'` is escaped as ffconcat wants.
fn ffconcat(entries: &[(String, f64)]) -> String {
    let quote = |f: &str| f.replace('\'', "'\\''");
    let mut s = String::from("ffconcat version 1.0\n");
    for (file, d) in entries {
        s.push_str(&format!("file '{}'\nduration {d:.2}\n", quote(file)));
    }
    if let Some((file, _)) = entries.last() {
        s.push_str(&format!("file '{}'\n", quote(file)));
    }
    s
}

#[cfg(test)]
fn concat_list(frames: &[(usize, f64)], end: f64) -> String {
    let entries: Vec<(String, f64)> = concat_entries(frames, end)
        .into_iter()
        .map(|(i, d)| (frame_name(i), d))
        .collect();
    ffconcat(&entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indexed(stamps: &[f64]) -> Vec<(usize, f64)> {
        stamps.iter().copied().enumerate().collect()
    }

    fn video(rec: &Recorder) -> Vec<f64> {
        rec.kept_frames().into_iter().map(|(_, t)| t).collect()
    }

    #[test]
    fn finish_reports_a_frame_that_failed_to_store() {
        let out = std::env::temp_dir().join(format!("wd-rec-err-{}.mp4", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(1.0, Ok(vec![0xff]));
        rec.add(2.0, Err("bad screencast frame: x".to_string()));
        rec.add(3.0, Ok(vec![0xff]));
        let err = rec.finish().expect_err("finish must fail");
        assert!(err.contains("bad screencast frame: x"), "{err}");
        let _ = fs::remove_dir_all(format!("{}.frames", out.display()));
    }

    #[test]
    fn concat_list_times_each_frame_until_the_next() {
        // 10.0 and 10.01 share tick 0; the later frame wins. Sum = end - start.
        let list = concat_list(&indexed(&[10.0, 10.01, 10.5, 12.0]), 13.25);
        assert_eq!(
            list,
            "ffconcat version 1.0\n\
             file '000001.jpg'\nduration 0.52\n\
             file '000002.jpg'\nduration 1.48\n\
             file '000003.jpg'\nduration 1.24\n\
             file '000003.jpg'\n"
        );
    }

    #[test]
    fn last_frame_survives_a_stop_right_after_it() {
        let list = concat_list(&indexed(&[10.0, 11.0]), 11.01);
        assert!(list.ends_with("file '000001.jpg'\nduration 0.04\nfile '000001.jpg'\n"));
        assert_eq!(grid_len(&[10.0, 11.0], 11.01), 1.04);
    }

    #[test]
    fn speed_shortens_only_what_follows_it() {
        let out = std::env::temp_dir().join(format!("wd-rec-speed-{}.mp4", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(10.0, Ok(vec![0xff]));
        rec.add(11.0, Ok(vec![0xff]));
        rec.set_speed(12.0, 4.0);
        rec.add(12.0, Ok(vec![0xff]));
        rec.add(16.0, Ok(vec![0xff]));
        // 2s at 1x, then 8s at 4x: the video is 4s, not 10s.
        assert_eq!(video(&rec), vec![10.0, 11.0, 12.0, 13.0]);
        assert_eq!(rec.at(20.0), 14.0);
        rec.discard();
    }

    #[test]
    fn a_late_frame_keeps_the_speed_it_was_captured_at() {
        let out = std::env::temp_dir().join(format!("wd-rec-late-{}.mp4", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(10.0, Ok(vec![0xff]));
        rec.set_speed(12.0, 0.5);
        // Captured at 11.0 (1x), delivered after the change to 0.5x.
        rec.add(11.0, Ok(vec![0xff]));
        rec.add(13.0, Ok(vec![0xff]));
        assert_eq!(video(&rec), vec![10.0, 11.0, 14.0]);
        rec.discard();
    }

    #[test]
    fn cues_map_to_the_video_clock_and_end_at_the_next() {
        let out = std::env::temp_dir().join(format!("wd-rec-cue-{}.mp4", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(10.0, Ok(vec![0xff]));
        rec.cue(11.0, "One", None, None);
        rec.set_speed(12.0, 4.0);
        rec.cue(16.0, "Two & <three>", Some(30.0), None);
        rec.cue(20.0, "", None, None); // clears "Two" early
        rec.cue(21.0, "gone", None, None);
        rec.cut(21.0, 25.0);
        let cues = rec.timed_cues(29.0, 4.75);
        let spans: Vec<_> = cues
            .iter()
            .map(|(s, e, c)| (*s, *e, c.text.as_str()))
            .collect();
        // 12..16 real at 4x is 1s of video; 21..25 is cut, so "gone" runs
        // 25..29 real at 4x: 1s.
        assert_eq!(
            spans,
            vec![
                (1.0, 3.0, "One"),
                (3.0, 4.0, "Two & <three>"),
                (4.25, 4.75, "gone")
            ]
        );
        let two = TakeCue {
            start: cues[1].0,
            end: cues[1].1,
            text: cues[1].2.text.clone(),
            audio: None,
        };
        assert_eq!(
            webvtt(&[(two.start, two.end, &two)]),
            "WEBVTT\n\n00:00:03.000 --> 00:00:04.000\nTwo &amp; &lt;three>\n"
        );
        rec.discard();
    }

    #[test]
    fn a_caption_free_take_removes_the_old_subtitles() {
        // No video extension: frames only, so no ffmpeg is needed.
        let out = std::env::temp_dir().join(format!("wd-rec-vtt-{}", std::process::id()));
        let vtt = out.with_extension("vtt");
        let take = |caption: bool| {
            let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
            // Fixed times: two `now_secs()` calls can share a microsecond,
            // which gives the cue no length and no subtitles.
            let t = now_secs() - 10.0;
            rec.add(t, Ok(vec![0xff]));
            if caption {
                rec.cue(t, "hi", Some(t + 1.0), None);
            }
            let done = rec.finish().unwrap();
            let _ = fs::remove_dir_all(&done.path);
            done.subtitles
        };
        assert!(take(true).is_some() && vtt.exists());
        assert!(take(false).is_none() && !vtt.exists());
    }

    #[test]
    fn music_loops_under_the_whole_video_and_its_narration() {
        let ff = |args: &[&str]| Command::new("ffmpeg").args(args).output();
        if ff(&["-version"]).is_err() {
            return; // No ffmpeg: nothing to mix with.
        }
        let dir = std::env::temp_dir().join(format!("wd-rec-music-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (jpg, bed, out) = (dir.join("f.jpg"), dir.join("bed.wav"), dir.join("v.mp4"));
        let lavfi = |src: &str, extra: &[&str], to: &Path| {
            let mut args = vec!["-y", "-loglevel", "error", "-f", "lavfi", "-i", src];
            args.extend(extra);
            args.push(to.to_str().unwrap());
            assert!(ff(&args).unwrap().status.success(), "make {}", to.display());
        };
        lavfi("color=c=red:s=32x32", &["-frames:v", "1"], &jpg);
        // Shorter than the video, so it has to loop.
        lavfi("sine=d=1", &[], &bed);

        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        assert!(rec.set_music("no-such-bed.wav").is_err());
        rec.set_music(bed.to_str().unwrap()).unwrap();
        let t = now_secs() - 10.0;
        rec.add(t, Ok(fs::read(&jpg).unwrap()));
        rec.add(t + 3.0, Ok(fs::read(&jpg).unwrap()));
        // Narration mixes over the bed.
        rec.cue(t + 0.5, "hi", Some(t + 1.5), Some(bed.clone()));
        let done = rec.finish().unwrap();
        assert!(done.encoded && done.notes.is_empty(), "{:?}", done.notes);

        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "a", "-show_entries"])
            .args(["stream=duration", "-of", "csv=p=0"])
            .arg(&out)
            .output()
            .unwrap();
        let secs: f64 = String::from_utf8_lossy(&probe.stdout)
            .trim()
            .parse()
            .unwrap();
        assert!(secs > 2.5, "music runs the whole video, got {secs}s");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn music_parses_as_a_record_option_in_any_order() {
        use crate::dsl::{parse_script, Step};
        let want = |takes: bool| {
            let (path, crf, music) = ("d.mp4".to_string(), Some(20), Some("bed.mp3".to_string()));
            if takes {
                Step::RecordTakes { path, crf, music }
            } else {
                Step::Record {
                    path: Some(path),
                    crf,
                    music,
                }
            }
        };
        let one = |line: &str| parse_script(line, 1000).unwrap().remove(0);
        assert_eq!(one("record d.mp4 music bed.mp3 crf 20"), want(false));
        assert_eq!(one("record d.mp4 crf 20 takes music bed.mp3"), want(true));
        assert!(parse_script("record d.mp4 music", 1000).is_err());
    }

    #[test]
    fn mp4_defaults_to_crf_18_and_honours_an_explicit_value() {
        let has =
            |args: &[String], value: &str| args.windows(2).any(|w| w[0] == "-crf" && w[1] == value);
        assert!(has(&codecs("mp4", None), "18"));
        assert!(has(&codecs("mov", Some(16)), "16"));
        assert!(!codecs("webm", None).iter().any(|a| a == "-crf"));
    }

    #[test]
    fn a_drop_omits_its_span_and_a_caption_inside_it() {
        let out = std::env::temp_dir().join(format!("wd-rec-drop-{}", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(0.0, Ok(vec![1]));
        rec.begin_drop(5.0);
        rec.add(6.0, Ok(vec![2]));
        rec.add(7.0, Ok(vec![3]));
        rec.cue(6.0, "hidden", Some(7.0), None);
        rec.end_drop(8.0);
        rec.add(9.0, Ok(vec![4]));
        rec.cue(8.0, "kept", None, None);
        assert_eq!(rec.at(6.0), rec.at(5.0));
        assert_eq!(rec.at(9.0), rec.at(8.0) + 1.0);
        let texts: Vec<_> = rec
            .timed_cues(10.0, rec.at(10.0))
            .iter()
            .map(|(_, _, c)| c.text.as_str())
            .collect();
        assert_eq!(texts, vec!["kept"]);
        let frames = rec.kept_frames();
        assert_eq!(
            frames.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            vec![0, 2, 3]
        );
        // The drop's last frame is the screen when the video resumes.
        assert_eq!(frames[1].1, rec.at(8.0));
        let list = concat_list(&frames, rec.at(10.0));
        assert!(list.contains("000000.jpg"), "{list}");
        assert!(!list.contains("000001.jpg"), "{list}");
        assert!(list.contains("000002.jpg"), "{list}");
        assert!(list.contains("000003.jpg"), "{list}");
        rec.discard();
    }

    #[test]
    fn a_cut_keeps_only_its_last_frame_at_the_cut_end() {
        let out = std::env::temp_dir().join(format!("wd-rec-cut-frames-{}", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(0.5, Ok(vec![0]));
        rec.add(1.0, Ok(vec![1]));
        rec.add(2.0, Ok(vec![2]));
        rec.add(3.0, Ok(vec![3]));
        rec.cut(1.0, 4.0);
        rec.add(4.1, Ok(vec![4]));
        let video = video(&rec);
        assert!(video.windows(2).all(|w| w[1] >= w[0]), "{video:?}");
        // Frames 1 and 2 never play; 3 (the screen when the cut ends) holds until 4.
        let want = [0.5, 1.0, 1.1];
        assert_eq!(video.len(), want.len(), "{video:?}");
        assert!(
            video.iter().zip(want).all(|(v, w)| (v - w).abs() < 1e-9),
            "{video:?}"
        );
        assert_eq!(
            rec.kept_frames()
                .iter()
                .map(|(i, _)| *i)
                .collect::<Vec<_>>(),
            vec![0, 3, 4]
        );
        rec.discard();
    }

    #[test]
    fn cues_start_from_a_kept_frame_inside_a_cut() {
        let out = std::env::temp_dir().join(format!("wd-rec-cut-origin-{}", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.add(2.0, Ok(vec![2]));
        rec.add(3.0, Ok(vec![3]));
        rec.cut(1.0, 4.0);
        rec.add(5.0, Ok(vec![5]));
        rec.cue(5.0, "late", Some(6.0), None);
        // Frame 3 opens the video at 1; the cue plays one second after it.
        assert_eq!(rec.origin(), 1.0);
        let cues = rec.timed_cues(6.0, 2.0);
        assert_eq!((cues[0].0, cues[0].1), (1.0, 2.0));
        rec.discard();
    }

    #[test]
    fn cut_freezes_the_video_clock() {
        let out = std::env::temp_dir().join(format!("wd-rec-cut-{}.mp4", std::process::id()));
        let mut rec = Recorder::start(out.to_str().unwrap()).unwrap();
        rec.set_speed(1.0, 2.0);
        rec.cut(5.0, 9.0);
        assert_eq!(rec.at(7.0), 3.0);
        assert_eq!(rec.at(11.0), 4.0);
        assert_eq!(rec.speed(), 2.0);
        rec.discard();
    }

    #[test]
    fn a_joined_list_names_frames_relative_to_its_folder() {
        let root = Path::new("/tmp/a\nb/out.takes");
        let entries = [(root.join("01-x/000000.jpg").display().to_string(), 0.5)];
        assert_eq!(
            relative_to(root, &entries).unwrap(),
            [("01-x/000000.jpg".to_string(), 0.5)]
        );
        assert!(relative_to(Path::new("/elsewhere"), &entries).is_err());
    }

    #[test]
    fn only_the_opening_chapter_moves_to_the_bridge() {
        let take = |chapters: Vec<(f64, String)>| Take {
            dir: PathBuf::from("/r"),
            entries: Vec::new(),
            len: 1.0,
            cues: Vec::new(),
            chapters,
        };
        let parts = [
            Part {
                take: take(Vec::new()),
                bridge: false,
            },
            Part {
                take: take(Vec::new()),
                bridge: true,
            },
            Part {
                take: take(vec![(0.0, "open".into()), (0.02, "next".into())]),
                bridge: false,
            },
        ];
        let all = lay_out(Path::new("/r"), &parts);
        assert_eq!(all.chapters, [(1.0, "open".into()), (2.02, "next".into())]);
    }

    #[test]
    fn chapters_run_to_the_next_cue_and_escape_markup() {
        let meta = ffmetadata(&[(0.0, "a=b;#".into()), (2.5, "next".into())], 4.0);
        assert!(
            meta.contains("START=0\nEND=2500\ntitle=a\\=b\\;\\#\n"),
            "{meta}"
        );
        assert!(
            meta.contains("START=2500\nEND=4000\ntitle=next\n"),
            "{meta}"
        );
    }

    #[test]
    fn grid_len_matches_the_listed_durations() {
        assert_eq!(grid_len(&[10.0, 10.01, 10.5, 12.0], 13.25), 3.24);
    }

    #[test]
    fn only_video_extensions_encode() {
        assert_eq!(video_ext("demo.mp4"), Some("mp4"));
        assert_eq!(video_ext("out/demo.gif"), Some("gif"));
        assert_eq!(video_ext("demo"), None);
        assert_eq!(video_ext("demo.png"), None);
    }
}
