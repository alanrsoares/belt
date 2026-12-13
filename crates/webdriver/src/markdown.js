// `markdown`: the readable content of `root` as Markdown. Skips chrome
// (nav, header, footer, aside), scripts and hidden elements; keeps headings,
// paragraphs, links, lists, code, quotes, images and simple tables.
(root) => {
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'SVG', 'CANVAS', 'IFRAME',
    'NAV', 'HEADER', 'FOOTER', 'ASIDE', 'FORM', 'BUTTON', 'SELECT', 'INPUT', 'TEXTAREA']);
  const INLINE = /^(A|B|STRONG|EM|I|U|S|CODE|KBD|SPAN|BR|IMG|SMALL|SUP|SUB|MARK|ABBR|TIME|LABEL|Q|CITE)$/;
  const hidden = (el) => {
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return true;
    const s = getComputedStyle(el);
    return s.display === 'none' || s.visibility === 'hidden';
  };
  const squash = (t) => t.replace(/\s+/g, ' ');
  const abs = (u) => { try { return new URL(u, location.href).href; } catch { return u; } };

  // One node as inline Markdown.
  const one = (n) => {
    if (n.nodeType === 3) return squash(n.textContent);
    if (n.nodeType !== 1 || SKIP.has(n.tagName) || hidden(n)) return '';
    const t = n.tagName;
    const inner = inline(n).trim();
    if (t === 'BR') return '\n';
    if (t === 'A') {
      const href = n.getAttribute('href');
      return href && inner && !href.startsWith('javascript:') ? `[${inner}](${abs(href)})` : inner;
    }
    if (t === 'STRONG' || t === 'B') return inner && `**${inner}**`;
    if (t === 'EM' || t === 'I') return inner && `*${inner}*`;
    if (t === 'CODE') return '`' + n.textContent + '`';
    if (t === 'IMG') {
      const alt = n.getAttribute('alt');
      return alt ? `![${squash(alt)}](${abs(n.getAttribute('src') || '')})` : '';
    }
    return inline(n);
  };
  const inline = (node) => [...node.childNodes].map(one).join('');

  const blocks = [];
  const push = (s) => { s = s.replace(/[ \t]+\n/g, '\n').trim(); if (s) blocks.push(s); };
  // A whole list, nested lists indented, as one block.
  const list = (el, depth = 0, lines = []) => {
    let i = 1;
    for (const li of el.children) {
      if (li.tagName !== 'LI' || hidden(li)) continue;
      const mark = el.tagName === 'OL' ? `${i++}.` : '-';
      const nested = [...li.children].filter((c) => c.tagName === 'UL' || c.tagName === 'OL');
      const text = [...li.childNodes].filter((c) => !nested.includes(c)).map(one).join('');
      lines.push('  '.repeat(depth) + mark + ' ' + squash(text).trim());
      nested.forEach((sub) => list(sub, depth + 1, lines));
    }
    return lines;
  };
  const table = (el) => {
    const rows = [...el.querySelectorAll('tr')].map((tr) =>
      [...tr.children].map((c) => inline(c).trim().replace(/\|/g, '\\|')));
    if (!rows.length) return;
    const width = Math.max(...rows.map((r) => r.length));
    const line = (r) => '| ' + Array.from({ length: width }, (_, i) => r[i] || '').join(' | ') + ' |';
    push([line(rows[0]), line(Array(width).fill('---')), ...rows.slice(1).map(line)].join('\n'));
  };
  const walk = (el) => {
    // Text and inline elements between blocks form one paragraph.
    let run = '';
    for (const n of el.childNodes) {
      if (n.nodeType === 3 || (n.nodeType === 1 && INLINE.test(n.tagName))) { run += one(n); continue; }
      if (n.nodeType !== 1 || SKIP.has(n.tagName) || hidden(n)) continue;
      push(run);
      run = '';
      const t = n.tagName;
      if (/^H[1-6]$/.test(t)) push('#'.repeat(+t[1]) + ' ' + inline(n).trim());
      else if (t === 'UL' || t === 'OL') push(list(n).join('\n'));
      else if (t === 'PRE') push('```\n' + n.textContent.replace(/\n$/, '') + '\n```');
      else if (t === 'BLOCKQUOTE') push(inline(n).trim().split('\n').map((l) => '> ' + l).join('\n'));
      else if (t === 'TABLE') table(n);
      else if (t === 'HR') push('---');
      else if (t === 'P') push(inline(n));
      else walk(n);
    }
    push(run);
  };
  walk(root);
  return blocks.join('\n\n');
}
