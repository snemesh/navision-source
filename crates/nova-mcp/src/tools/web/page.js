// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// What nova-mcp asks of a page through DevTools (Runtime.evaluate): an
// expression whose value is an object of functions. Elements a person can
// use get a number of their own (data-nova-ref), kept while the page lives,
// so the agent acts on "@12" without looking. Nothing here changes the page
// beyond that attribute, scrolling an element into view and focusing it.
(() => {
  const SEL = 'a[href],button,input,textarea,select,summary,label[for],[role=button],[role=link],[role=checkbox],[role=radio],' +
    '[role=switch],[role=tab],[role=menuitem],[role=option],[role=combobox],[role=textbox],[role=searchbox],[onclick],[contenteditable=""],[contenteditable=true],[tabindex]:not([tabindex="-1"])';
  const clip = (s, n) => { s = (s || '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 1) + '…' : s; };
  const shown = el => {
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return false;
    const st = getComputedStyle(el);
    return st.visibility !== 'hidden' && st.display !== 'none' && st.opacity !== '0';
  };
  const labelOf = el => {
    const by = el.getAttribute('aria-labelledby');
    const lab = by ? by.split(/\s+/).map(id => document.getElementById(id)).filter(Boolean).map(e => e.innerText).join(' ') : '';
    const forIt = el.id ? Array.from(document.querySelectorAll('label[for="' + CSS.escape(el.id) + '"]')).map(l => l.innerText).join(' ') : '';
    const wrap = el.closest('label');
    return clip(el.getAttribute('aria-label') || lab || forIt || (wrap && wrap !== el ? wrap.innerText : '') || el.getAttribute('placeholder') ||
      el.getAttribute('title') || el.getAttribute('alt') || (el.tagName === 'INPUT' ? '' : el.innerText) || el.getAttribute('name') || el.value || '', 80);
  };
  const kind = el => {
    const role = el.getAttribute('role');
    if (role) return role;
    const t = el.tagName.toLowerCase();
    if (t === 'a') return 'link';
    if (t === 'input') return (el.type || 'text') === 'text' ? 'field' : el.type;
    if (t === 'textarea') return 'field';
    if (t === 'select') return 'select';
    if (el.isContentEditable) return 'field';
    return t;
  };
  let next = 0;
  const refOf = el => {
    if (!el.dataset.novaRef) {
      if (!next) next = 1 + Math.max(0, ...Array.from(document.querySelectorAll('[data-nova-ref]')).map(e => +e.dataset.novaRef || 0));
      el.dataset.novaRef = String(next++);
    }
    return '@' + el.dataset.novaRef;
  };
  const usable = () => Array.from(document.querySelectorAll(SEL)).filter(shown);
  const line = el => {
    const k = kind(el);
    let s = refOf(el) + ' ' + k + ' "' + labelOf(el) + '"';
    if ('value' in el && k !== 'checkbox' && k !== 'radio' && el.type !== 'password' && el.value) s += ' = "' + clip(el.value, 60) + '"';
    if (el.type === 'password' && el.value) s += ' = (hidden)';
    if (el.checked) s += ' [checked]';
    if (el.disabled) s += ' [disabled]';
    if (k === 'link' && el.href) s += ' → ' + clip(el.href, 100);
    return s;
  };
  const words = s => (s || '').toLowerCase().replace(/ё/g, 'е').replace(/\s+/g, ' ').trim();
  const find = q => {
    if (q.ref) {
      const el = document.querySelector('[data-nova-ref="' + String(q.ref).replace(/^@/, '') + '"]');
      return el ? [el] : [];
    }
    if (q.selector) return Array.from(document.querySelectorAll(q.selector)).filter(shown);
    const want = words(q.text);
    const scored = usable().map(el => {
      const said = words(labelOf(el));
      const field = /field|select|combobox|textbox|searchbox|email|search|password|number|tel|url/.test(kind(el));
      let s = said === want ? 4 : said.startsWith(want) ? 3 : said.includes(want) ? 2 : 0;
      if (s && q.field) s += field ? 1 : -2;
      return [s, el];
    }).filter(([s]) => s > 0);
    scored.sort((a, b) => b[0] - a[0]);
    return scored.filter(([s]) => s === (scored[0] || [0])[0]).map(([, el]) => el);
  };
  const where = el => {
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  };
  return {
    read(max, chars) {
      const all = usable();
      const text = clip(document.body ? document.body.innerText : '', chars);
      return { url: location.href, title: document.title, total: all.length, items: all.slice(0, max).map(line), text };
    },
    // The element a query names: its line and centre (scrolled into view), or the candidates.
    aim(q) {
      const els = find(q);
      if (els.length === 0) return { error: 'nothing on the page fits' };
      if (els.length > 1 && !q.ref && !q.selector && !q.first) return { error: 'several fit equally', candidates: els.slice(0, 8).map(line) };
      const el = els[0];
      return Object.assign({ line: line(el), ref: refOf(el), field: /field|select|combobox|textbox|searchbox|email|search|password|number|tel|url/.test(kind(el)) }, where(el));
    },
    // Focus a field and select what it holds, so typing replaces it.
    focus(ref) {
      const el = document.querySelector('[data-nova-ref="' + ref.replace(/^@/, '') + '"]');
      if (!el) return false;
      el.focus();
      if (el.select) el.select(); else if (el.isContentEditable) document.getSelection().selectAllChildren(el);
      return true;
    },
    // A select's option by its words or value.
    choose(ref, value) {
      const el = document.querySelector('[data-nova-ref="' + ref.replace(/^@/, '') + '"]');
      if (!el || el.tagName !== 'SELECT') return null;
      const w = words(value);
      const o = Array.from(el.options).find(o => words(o.text) === w || o.value === value) || Array.from(el.options).find(o => words(o.text).includes(w));
      if (!o) return Array.from(el.options).map(o => o.text);
      el.value = o.value;
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return o.text;
    },
    // Resolves once the page is loaded and its DOM stayed still for quietMs, or after capMs.
    settle(quietMs, capMs) {
      return new Promise(done => {
        const start = Date.now();
        let last = Date.now();
        const mo = new MutationObserver(() => { last = Date.now(); });
        mo.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
        const check = () => {
          const now = Date.now();
          if ((document.readyState === 'complete' && now - last >= quietMs) || now - start >= capMs) {
            mo.disconnect();
            done({ quiet: now - start < capMs, ms: now - start, url: location.href, title: document.title });
          } else setTimeout(check, 50);
        };
        check();
      });
    },
  };
})()
