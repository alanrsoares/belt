//! Locator resolution helpers injected into the page.
//!
//! Supports three spec forms so scripts can target elements the way a person
//! describes them rather than by brittle CSS alone:
//!
//! - `text=Some label` — innermost element whose text contains the substring
//! - `role=button:Save` — implicit/explicit ARIA role plus accessible name
//! - `sel=<css>` or a bare CSS selector
//! - `a >> b` — `b` searched only inside the element `a` matches
//!
//! The prelude is idempotent and re-evaluated with every script, because a
//! navigation wipes the page's JS context.

/// JS prelude defining `window.__wd`. Prepended to any script using a locator.
pub const PRELUDE: &str = r#"window.__wd = window.__wd || {
  visible(el) {
    if (!el) return false;
    if (!el.getClientRects().length) return false;
    const s = getComputedStyle(el);
    return s.visibility !== 'hidden' && s.display !== 'none' && parseFloat(s.opacity) > 0;
  },
  // Chrome's order: labels, then content, then `title` (a tooltip) and
  // `placeholder`. Labels come before `value`, so a filled field still
  // matches its label.
  name(el) {
    const text = (e) => ((e && e.textContent) || '').trim();
    const join = (els) => els.map(text).filter(Boolean).join(' ');
    const ids = (el.getAttribute('aria-labelledby') || '').split(/\s+/).filter(Boolean);
    // A fieldset is named by its first <legend>, and a table by its
    // <caption>; both sit before generic labels in the name order.
    const legend = el.tagName === 'FIELDSET' && el.querySelector('legend');
    const caption = el.tagName === 'TABLE' && el.querySelector('caption');
    // A field's text is its options or initial value, never its name.
    const field = /^(INPUT|SELECT|TEXTAREA)$/.test(el.tagName);
    const pressable = el.tagName === 'INPUT' && /^(submit|button|reset)$/i.test(el.type);
    const v = join(ids.map((id) => document.getElementById(id))) ||
      (legend ? text(legend) : '') || (caption ? text(caption) : '') ||
      el.getAttribute('aria-label') ||
      join(Array.from(el.labels || [])) ||
      el.getAttribute('alt') ||
      (field ? '' : text(el)) ||
      (pressable ? el.value : '') ||
      el.getAttribute('title') || el.getAttribute('placeholder') || el.value || '';
    // Accessible names collapse formatting whitespace, line breaks included.
    return String(v).replace(/\s+/g, ' ').trim().toLowerCase();
  },
  role(el) {
    const explicit = el.getAttribute('role');
    if (explicit) return explicit;
    const tag = el.tagName.toLowerCase();
    if (tag === 'a') return el.hasAttribute('href') ? 'link' : null;
    if (tag === 'input') {
      const t = (el.type || 'text').toLowerCase();
      if (t === 'submit' || t === 'button' || t === 'reset') return 'button';
      if (t === 'checkbox' || t === 'radio') return t;
      if (t === 'search') return 'searchbox';
      return 'textbox';
    }
    // A <section> is a region only when it has a name; a bare one is generic.
    const region = tag === 'section' && window.__wd.name(el) !== '';
    return {
      button: 'button', select: 'combobox', textarea: 'textbox', img: 'img',
      h1: 'heading', h2: 'heading', h3: 'heading', h4: 'heading', h5: 'heading',
      h6: 'heading', nav: 'navigation', table: 'table', ul: 'list', ol: 'list',
      li: 'listitem', form: 'form', dialog: 'dialog', main: 'main',
      header: 'banner', footer: 'contentinfo', summary: 'button',
      fieldset: 'group', legend: 'none',
      hr: 'separator', progress: 'progressbar', meter: 'meter',
      output: 'status', article: 'article', aside: 'complementary',
      option: 'option', section: region ? 'region' : null
    }[tag] || null;
  },
  // `data-wd-overlay` marks the recording cursor and captions, never targets.
  // `a >> b` finds `a`, then `b` among its descendants, so two same-named
  // controls (a toolbar `Delete` and a dialog `Delete`) can be told apart.
  // `visible` prefers the first visible match: responsive apps often render a
  // control twice and hide one copy with CSS.
  // With none visible, the first hidden match still comes back, so a miss
  // can say "matched but is not visible".
  find(spec, visible) {
    const shown = visible && window.__wd.findAll(spec, true).find(window.__wd.visible);
    return shown || window.__wd.findAll(spec, false)[0] || null;
  },
  // `visible` drops hidden `text=` matches of the last part before the
  // innermost pick, so a hidden inner copy never shadows a visible button.
  findAll(spec, visible) {
    const parts = window.__wd.split(spec);
    return parts.reduce(
      (roots, part, i) => Array.from(new Set(roots.flatMap((r) =>
        window.__wd.findIn(r, part.trim(), visible && i === parts.length - 1)))),
      [document]
    );
  },
  // Splits on ` >> ` outside CSS brackets, parentheses and quotes, so
  // `sel=[aria-label="A >> B"]` stays whole. `text=` and `role=` values are
  // plain text: an apostrophe there is not a quote.
  split(spec) {
    const parts = [];
    let from = 0, depth = 0, quote = null, plain = false;
    const begin = (i) => {
      plain = /^\s*(text|role)=/.test(spec.slice(i, i + 12));
      depth = 0;
      quote = null;
    };
    begin(0);
    for (let i = 0; i < spec.length; i++) {
      const ch = spec[i];
      if (!plain) {
        if (quote) {
          if (ch === '\\') i++;
          else if (ch === quote) quote = null;
          continue;
        }
        if (ch === '"' || ch === "'") quote = ch;
        else if (ch === '[' || ch === '(') depth++;
        else if (ch === ']' || ch === ')') depth = Math.max(0, depth - 1);
        if (quote) continue;
      }
      if (depth === 0 && /^\s>>\s/.test(spec.slice(i, i + 4))) {
        parts.push(spec.slice(from, i));
        from = i + 4;
        i = from - 1;
        begin(from);
      }
    }
    parts.push(spec.slice(from));
    return parts;
  },
  findIn(root, spec, visible) {
    const all = () => (root === document ? document.body : root).querySelectorAll('*:not([data-wd-overlay])');
    const filter = (f) => Array.prototype.filter.call(all(), f);
    if (spec.startsWith('text=')) {
      const want = spec.slice(5).trim().toLowerCase();
      const hits = filter((e) => (e.textContent || '').trim().toLowerCase().includes(want) &&
        (!visible || window.__wd.visible(e)));
      // Innermost match wins, so a wrapper div never shadows its own button.
      return hits.filter((e) => !hits.some((o) => o !== e && e.contains(o)));
    }
    if (spec.startsWith('role=')) {
      // `role=button`, `role=button:Publish`, `role=button:="Publish"`:
      // the first `:` separates the role, an optional `=` on the name
      // demands a full-name match. Quotes around the name are delimiters.
      const unquote = (s) => {
        const q = s.slice(0, 1);
        return s.length >= 2 && q !== '' && (q === '"' || q === "'") && s.slice(-1) === q
          ? s.slice(1, -1) : s;
      };
      const rest = spec.slice(5);
      const sep = rest.indexOf(':');
      const role = (sep < 0 ? rest : rest.slice(0, sep)).trim().toLowerCase();
      let namePart = sep < 0 ? null : rest.slice(sep + 1).trim();
      const exact = namePart !== null && namePart.slice(0, 1) === '=';
      if (exact) namePart = namePart.slice(1).trim();
      if (namePart !== null) namePart = unquote(namePart);
      const want = namePart === null ? null : namePart.toLowerCase();
      const matches = filter((e) => window.__wd.role(e) === role &&
        (want === null || window.__wd.name(e).includes(want)));
      // An exact name (case-insensitive, whitespace collapsed by name())
      // wins over a substring, so `:Publish` hits the button named
      // "Publish", not one merely containing it; `:="..."` refuses the
      // substring fallback.
      if (want !== null) {
        const precise = matches.filter((e) => window.__wd.name(e) === want);
        if (precise.length || exact) return precise;
      }
      return matches;
    }
    return Array.from(root.querySelectorAll(spec.startsWith('sel=') ? spec.slice(4) : spec));
  },
  require(spec) {
    const el = window.__wd.find(spec);
    if (!el) throw new Error('no element matched locator: ' + spec);
    return el;
  }
};
"#;

/// Prepend the prelude to `body` so `window.__wd` is guaranteed to exist.
pub fn with_prelude(body: &str) -> String {
    format!("{PRELUDE}\n{body}")
}
