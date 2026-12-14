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
  // Chrome's order: labelledby, aria-label, then native labels (<label>,
  // a fieldset's own <legend>, a table's own <caption>, a figure's own
  // <figcaption>, `alt`), content, then `title` (a tooltip) and
  // `placeholder`. Labels come before `value`, so a filled field still
  // matches its label. `display` keeps the case and drops a field's value,
  // so a printed name never leaks typed text (a password); matching goes
  // through `name()`.
  label(el, display) {
    const wd = window.__wd;
    const text = (e) => ((e && e.textContent) || '').trim();
    const join = (els) => els.map(text).filter(Boolean).join(' ');
    const ids = (el.getAttribute('aria-labelledby') || '').split(/\s+/).filter(Boolean);
    const tag = el.tagName;
    const own = wd.captions[tag];
    const pressable = tag === 'INPUT' && /^(submit|button|reset)$/i.test(el.type);
    const v = join(ids.map((id) => document.getElementById(id))) ||
      el.getAttribute('aria-label') ||
      join(Array.from(el.labels || [])) ||
      (own ? text(el.querySelector(own)) : '') ||
      el.getAttribute('alt') ||
      // Only some roles take their name from content, as in Chrome: a
      // dialog, list or group is never named by everything inside it, and a
      // field's text is its options or initial value.
      (wd.fromContent.has(wd.role(el)) ? text(el) : '') ||
      (pressable ? el.value : '') ||
      el.getAttribute('title') || el.getAttribute('placeholder') ||
      (display ? '' : el.value) || '';
    // Accessible names collapse formatting whitespace, line breaks included.
    return String(v).replace(/\s+/g, ' ').trim();
  },
  name(el) {
    return window.__wd.label(el, false).toLowerCase();
  },
  // The child element that names its parent, by the parent's tag.
  captions: {
    FIELDSET: ':scope > legend', TABLE: ':scope > caption', FIGURE: ':scope > figcaption'
  },
  // Roles named from their content (ARIA's "name from: contents").
  fromContent: new Set([
    'button', 'cell', 'checkbox', 'columnheader', 'gridcell', 'heading', 'link',
    'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'radio', 'row',
    'rowheader', 'switch', 'tab', 'tooltip', 'treeitem'
  ]),
  // Built once: `role()` runs for every element on each probe.
  roles: {
    button: 'button', textarea: 'textbox', img: 'img',
    h1: 'heading', h2: 'heading', h3: 'heading', h4: 'heading', h5: 'heading',
    h6: 'heading', nav: 'navigation', table: 'table', ul: 'list', ol: 'list',
    menu: 'list', li: 'listitem', dialog: 'dialog', main: 'main',
    summary: 'button', fieldset: 'group', legend: 'none', details: 'group',
    optgroup: 'group', address: 'group', hgroup: 'group',
    hr: 'separator', progress: 'progressbar', meter: 'meter',
    output: 'status', article: 'article', aside: 'complementary',
    option: 'option', datalist: 'listbox', tr: 'row', thead: 'rowgroup',
    tbody: 'rowgroup', tfoot: 'rowgroup', figure: 'figure', dd: 'definition',
    dt: 'term', search: 'search', p: 'paragraph', blockquote: 'blockquote'
  },
  inputs: {
    submit: 'button', button: 'button', reset: 'button', image: 'button',
    checkbox: 'checkbox', radio: 'radio', search: 'searchbox',
    range: 'slider', number: 'spinbutton', hidden: null
  },
  role(el) {
    // An explicit role is a token list; the first token wins, any case.
    const explicit = (el.getAttribute('role') || '').trim().toLowerCase().split(/\s+/)[0];
    if (explicit) return explicit;
    const wd = window.__wd;
    const tag = el.tagName.toLowerCase();
    // An authored name (never content) makes a <section> a region and a
    // <form> a form; bare ones are generic.
    const named = () => ['aria-label', 'aria-labelledby', 'title']
      .some((a) => (el.getAttribute(a) || '').trim());
    switch (tag) {
      case 'a': case 'area': return el.hasAttribute('href') ? 'link' : null;
      case 'input': {
        const t = (el.type || 'text').toLowerCase();
        if (t in wd.inputs) return wd.inputs[t];
        // A text-like field with a suggestion list is a combobox.
        return el.hasAttribute('list') ? 'combobox' : 'textbox';
      }
      case 'select': return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
      case 'img': return el.getAttribute('alt') === '' ? 'none' : 'img';
      case 'section': return named() ? 'region' : null;
      case 'form': return named() ? 'form' : null;
      // Page-wide only outside sectioning content.
      case 'header': case 'footer':
        if (el.parentElement && el.parentElement.closest('article, aside, main, nav, section')) return null;
        return tag === 'header' ? 'banner' : 'contentinfo';
      case 'td': {
        const grid = el.closest('table');
        return grid && /^(grid|treegrid)$/i.test(grid.getAttribute('role') || '') ? 'gridcell' : 'cell';
      }
      case 'th': {
        const scope = (el.getAttribute('scope') || '').toLowerCase();
        if (scope === 'row' || scope === 'rowgroup') return 'rowheader';
        if (scope === 'col' || scope === 'colgroup' || el.closest('thead')) return 'columnheader';
        // A header leading a row of data cells heads that row.
        const row = el.parentElement;
        const lead = row && row.firstElementChild === el && row.querySelector(':scope > td');
        return lead ? 'rowheader' : 'columnheader';
      }
      default: return wd.roles[tag] || null;
    }
  },
  // `data-wd-overlay` marks the recording cursor and captions, never targets.
  // `a >> b` finds `a`, then `b` among its descendants, so two same-named
  // controls (a toolbar `Delete` and a dialog `Delete`) can be told apart.
  // `visible` prefers the first visible match: responsive apps often render a
  // control twice and hide one copy with CSS.
  // With none visible, the first hidden match still comes back, so a miss
  // can say "matched but is not visible". `enabled` likewise prefers the
  // first visible match that is enabled: a page often keeps a disabled twin
  // behind a dialog (#115).
  find(spec, visible, enabled) {
    const wd = window.__wd;
    const shown = visible ? wd.findAll(spec, true).filter(wd.visible) : [];
    const ready = enabled && shown.find((el) => !wd.disabled(el));
    return ready || shown[0] || wd.findAll(spec, false)[0] || null;
  },
  // As PROBE_JS judges it: a label by its control, `:disabled` (a disabled
  // fieldset too), or an `aria-disabled="true"` ancestor.
  disabled(el) {
    const c = el instanceof HTMLLabelElement && el.control ? el.control : el;
    return c.matches(':disabled') || !!c.closest('[aria-disabled="true"]');
  },
  // `visible` drops hidden `text=` and `role=` matches of the last part
  // before the innermost or exact-name pick, so a hidden copy never shadows
  // a visible one.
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
      // Top-down with pruning: a child's text is part of its parent's, so a
      // subtree whose top lacks the text is skipped whole. Hits come out in
      // document order.
      const hits = [];
      const walk = (el) => {
        for (const c of el.children) {
          if (c.hasAttribute('data-wd-overlay')) continue;
          if ((c.textContent || '').toLowerCase().includes(want)) {
            if (!visible || window.__wd.visible(c)) hits.push(c);
            walk(c);
          }
        }
      };
      walk(root === document ? document.body : root);
      // Innermost match wins, so a wrapper div never shadows its own button.
      // In document order, a hit holding another holds the very next one.
      return hits.filter((e, i) => !(hits[i + 1] && e.contains(hits[i + 1])));
    }
    if (spec.startsWith('role=')) {
      // `role=button`, `role=button:Publish`, `role=button:="Publish"`:
      // the first `:` separates the role, an optional `=` on the name
      // demands a full-name match. Quotes around the name are delimiters.
      const rest = spec.slice(5);
      const sep = rest.indexOf(':');
      const role = (sep < 0 ? rest : rest.slice(0, sep)).trim().toLowerCase();
      let want = sep < 0 ? null : rest.slice(sep + 1).trim();
      const exact = want !== null && want.startsWith('=');
      if (want !== null) {
        if (exact) want = want.slice(1).trim();
        const quoted = want.match(/^(["'])([\s\S]*)\1$/);
        // Normalised like name(): lowercase, whitespace collapsed.
        want = (quoted ? quoted[2] : want).replace(/\s+/g, ' ').trim().toLowerCase();
      }
      // Each name is computed once: it walks text and labels.
      let hits = filter((e) => window.__wd.role(e) === role)
        .map((e) => [e, want === null ? '' : window.__wd.name(e)])
        .filter(([, n]) => want === null || n.includes(want));
      // Visibility before the exact-name pick, so a hidden "Publish" never
      // hides a visible "Publish now". With nothing visible, `find` asks
      // again without `visible` and gets the hidden match for its message.
      if (visible) hits = hits.filter(([e]) => window.__wd.visible(e));
      // An exact name wins over a substring, so `:Publish` hits the button
      // named "Publish", not one merely containing it; `:="..."` refuses
      // the substring fallback.
      if (want !== null) {
        const precise = hits.filter(([, n]) => n === want);
        if (precise.length || exact) hits = precise;
      }
      return hits.map(([e]) => e);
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
