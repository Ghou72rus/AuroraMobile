/* Aurora chrome UI — talks to Rust through window.Aurora.post(json). */
(function () {
  'use strict';

  // ---------------------------------------------------------------
  // bridge (with a desktop demo fallback so the UI can be previewed)
  // ---------------------------------------------------------------
  var demo = (typeof window.Aurora === 'undefined' || !window.Aurora);
  function send(o) {
    var s = JSON.stringify(o);
    if (!demo) { try { window.Aurora.post(s); } catch (e) {} return; }
    // demo: emulate the Rust core locally
    setTimeout(function () { demoHandle(o); }, 0);
  }

  var state = {
    active: 0, theme: 'aurora', engine: 'google', homepage: '',
    desktop: false, incognitoPref: false, host: '', secure: false,
    newtab: true, canBack: false, loading: false, tabs: []
  };
  var history = [];
  var thumbs = {};
  var overlayOn = false;
  var panelView = 'tabs'; // tabs | history | settings
  var $ = function (id) { return document.getElementById(id); };

  // status bar padding from ?sb=
  var m = location.search.match(/[?&]sb=(\d+)/);
  if (m) document.documentElement.style.setProperty('--sb', m[1] + 'px');

  // ---------------------------------------------------------------
  // helpers
  // ---------------------------------------------------------------
  function el(tag, cls, html) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (html != null) e.innerHTML = html;
    return e;
  }
  function esc(s) {
    return String(s).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }
  function hostOf(u) {
    var h = String(u || '').replace(/^https?:\/\//, '').replace(/^www\./, '');
    return h.split(/[/?#]/)[0];
  }
  function toast(msg) {
    var t = $('toast');
    t.textContent = msg;
    t.classList.add('on');
    clearTimeout(t._h);
    t._h = setTimeout(function () { t.classList.remove('on'); }, 2100);
  }
  function activeTab() {
    for (var i = 0; i < state.tabs.length; i++) {
      if (state.tabs[i].id === state.active) return state.tabs[i];
    }
    return state.tabs[0] || null;
  }
  function overlay(show) {
    if (show === overlayOn) return;
    overlayOn = show;
    $('backdrop').classList.toggle('on', show);
    if (!show) {
      $('sheet').classList.remove('on');
      $('panel').classList.remove('on');
      $('suggest').classList.remove('on');
      $('omni').classList.remove('focused');
      $('url').blur();
      send({ c: 'overlay', on: 0 });
    } else {
      send({ c: 'overlay', on: 1 });
    }
  }
  function localClose() {
    // close overlays WITHOUT telling Rust (Rust already switched the mode)
    overlayOn = false;
    $('backdrop').classList.remove('on');
    $('sheet').classList.remove('on');
    $('panel').classList.remove('on');
    $('suggest').classList.remove('on');
    $('omni').classList.remove('focused');
    $('url').blur();
  }

  // ---------------------------------------------------------------
  // top bar
  // ---------------------------------------------------------------
  function renderBar() {
    var at = activeTab();
    var n = state.tabs.length;
    var cnt = $('tabCount');
    if (cnt.textContent !== String(n)) {
      cnt.textContent = n > 99 ? '99+' : String(n);
      cnt.style.animation = 'none';
      void cnt.offsetWidth;
      cnt.style.animation = '';
    }
    var input = $('url');
    if (document.activeElement !== input) {
      if (state.newtab || !at) {
        input.value = '';
        input.placeholder = 'Search or type a URL';
      } else {
        input.value = state.host || '';
        input.placeholder = 'Search or type a URL';
      }
    }
    var icon = $('omniIcon');
    if (state.newtab || !at) {
      icon.classList.add('searching');
      icon.innerHTML = '<svg viewBox="0 0 24 24" width="15" height="15"><path fill="currentColor" d="M15.5 14h-.79l-.28-.27a6.5 6.5 0 1 0-.7.7l.27.28v.79l5 4.99L20.49 19zm-6 0A4.5 4.5 0 1 1 14 9.5 4.5 4.5 0 0 1 9.5 14z"/></svg>';
    } else if (state.secure) {
      icon.classList.remove('searching');
      icon.innerHTML = '<svg viewBox="0 0 24 24" width="15" height="15"><path fill="currentColor" d="M12 2a5 5 0 0 0-5 5v3H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-8a2 2 0 0 0-2-2h-1V7a5 5 0 0 0-5-5zm-3 8V7a3 3 0 0 1 6 0v3H9z"/></svg>';
    } else {
      icon.classList.remove('searching');
      icon.innerHTML = '<svg viewBox="0 0 24 24" width="15" height="15"><path fill="currentColor" d="M12 2 1 21h22L12 2zm0 4.2L18.5 19H5.5L12 6.2zM11 10v5h2v-5h-2zm0 6v2h2v-2h-2z"/></svg>';
    }
    document.getElementById('app').setAttribute(
      'data-theme', (at && at.inc) ? 'incognito' : state.theme);
    $('desktopLabel').textContent = state.desktop ? 'Mobile' : 'Desktop';
    var dt = document.querySelector('[data-act="desktop"]');
    if (dt) dt.classList.toggle('active', state.desktop);
  }

  function renderProgress(p) {
    var bar = $('progress');
    var i = bar.firstElementChild;
    if (p >= 1 || p <= 0) {
      if (p >= 1) {
        i.style.transform = 'scaleX(1)';
        bar.classList.remove('on');
        setTimeout(function () { i.style.transform = 'scaleX(0)'; }, 320);
      }
    } else {
      bar.classList.add('on');
      i.style.transform = 'scaleX(' + Math.max(0.03, p) + ')';
    }
  }

  // ---------------------------------------------------------------
  // suggestions
  // ---------------------------------------------------------------
  function renderSuggest(q) {
    var ul = $('suggest');
    ul.innerHTML = '';
    q = (q || '').trim().toLowerCase();
    if (!q) { ul.classList.remove('on'); return; }
    var hits = [];
    for (var i = 0; i < history.length && hits.length < 5; i++) {
      var h = history[i];
      var t = (h.t || '').toLowerCase(), u = (h.u || '').toLowerCase();
      if (t.indexOf(q) >= 0 || u.indexOf(q) >= 0) hits.push(h);
    }
    // direct URL/search suggestion first
    var li0 = el('li', null,
      '<span class="sug-ic">🔍</span><span class="sug-txt"><b>' +
      esc($('url').value.trim()) + '</b><small>Go to / search</small></span>');
    li0.addEventListener('click', function () { submitOmni(); });
    ul.appendChild(li0);
    hits.forEach(function (h) {
      var li = el('li', null,
        '<span class="sug-ic">' + esc((hostOf(h.u)[0] || '?').toUpperCase()) + '</span>' +
        '<span class="sug-txt"><b>' + esc(h.t || hostOf(h.u)) + '</b><small>' +
        esc(h.u) + '</small></span>');
      li.addEventListener('click', function () {
        send({ c: 'openhist', u: h.u });
        localClose();
      });
      ul.appendChild(li);
    });
    ul.classList.add('on');
  }

  function submitOmni() {
    var q = $('url').value;
    if (!q.trim()) return;
    send({ c: 'navigate', q: q });
    $('url').blur();
    $('suggest').classList.remove('on');
    $('omni').classList.remove('focused');
  }

  // ---------------------------------------------------------------
  // panels
  // ---------------------------------------------------------------
  function showPanel(view) {
    panelView = view;
    $('panelTitle').textContent =
      view === 'tabs' ? 'Tabs' : view === 'history' ? 'History' : 'Settings';
    $('panelAction').classList.toggle('hidden', view !== 'history');
    $('viewTabs').classList.toggle('hidden', view !== 'tabs');
    $('viewHistory').classList.toggle('hidden', view !== 'history');
    $('viewSettings').classList.toggle('hidden', view !== 'settings');
    $('panel').classList.add('on');
    $('sheet').classList.remove('on');
    $('suggest').classList.remove('on');
    $('omni').classList.remove('focused');
    $('url').blur();
    if (!overlayOn) { overlayOn = true; $('backdrop').classList.add('on'); send({ c: 'overlay', on: 1 }); }
    if (view === 'tabs') { renderTabs(); send({ c: 'switcher' }); }
    if (view === 'history') { renderHistory(); send({ c: 'panel', name: 'history' }); }
    if (view === 'settings') { renderSettings(); }
  }

  function renderTabs() {
    var g = $('tabGrid');
    g.innerHTML = '';
    state.tabs.forEach(function (t) {
      var card = el('div', 'tab-card' + (t.id === state.active ? ' active' : ''));
      var th = el('div', 'tab-thumb');
      if (thumbs[t.id]) {
        th.innerHTML = '<img alt="" src="data:image/jpeg;base64,' + thumbs[t.id] + '">';
      } else {
        th.innerHTML = '<div class="ghost">' +
          esc((hostOf(t.url)[0] || '🌊').toUpperCase()) + '</div>';
      }
      if (t.loading) th.appendChild(el('div', 'tab-loading'));
      card.appendChild(th);
      if (t.inc) {
        var b = el('span', 'tab-badge', '🕶');
        card.appendChild(b);
      }
      var close = el('button', 'tab-close', '✕');
      close.addEventListener('click', function (ev) {
        ev.stopPropagation();
        card.style.transition = 'transform .2s, opacity .2s';
        card.style.transform = 'scale(.85)';
        card.style.opacity = '0';
        send({ c: 'closetab', id: t.id });
      });
      card.appendChild(close);
      var meta = el('div', 'tab-meta',
        '<span class="t">' + esc(t.title || 'New tab') +
        '<small>' + esc(t.url ? hostOf(t.url) : '') + '</small></span>');
      card.appendChild(meta);
      card.addEventListener('click', function () {
        send({ c: 'select', id: t.id });
        localClose();
      });
      g.appendChild(card);
    });
  }

  function timeAgo(ts) {
    if (!ts) return '';
    var s = Math.max(0, (Date.now() / 1000) - ts);
    if (s < 60) return 'now';
    if (s < 3600) return Math.floor(s / 60) + 'm';
    if (s < 86400) return Math.floor(s / 3600) + 'h';
    if (s < 604800) return Math.floor(s / 86400) + 'd';
    return new Date(ts * 1000).toLocaleDateString();
  }

  function renderHistory() {
    var ul = $('historyList');
    ul.innerHTML = '';
    $('historyEmpty').classList.toggle('hidden', history.length > 0);
    history.slice(0, 200).forEach(function (h, i) {
      var li = el('li', null,
        '<span class="h-av">' + esc((hostOf(h.u)[0] || '?').toUpperCase()) + '</span>' +
        '<span class="h-txt"><b>' + esc(h.t || hostOf(h.u)) + '</b><small>' +
        esc(h.u) + '</small></span>' +
        '<span class="h-time">' + esc(timeAgo(h.ts)) + '</span>');
      li.style.animationDelay = Math.min(i * 25, 300) + 'ms';
      li.addEventListener('click', function () {
        send({ c: 'openhist', u: h.u });
        localClose();
      });
      ul.appendChild(li);
    });
  }

  function renderSettings() {
    document.querySelectorAll('.swatch').forEach(function (s) {
      s.classList.toggle('sel', s.getAttribute('data-theme') === state.theme);
    });
    document.querySelectorAll('#engineSeg button').forEach(function (b) {
      b.classList.toggle('sel', b.getAttribute('data-engine') === state.engine);
    });
    $('homeInput').value = (state.homepage && state.homepage !== 'file:///android_asset/newtab.html')
      ? state.homepage : '';
    $('desktopToggle').checked = !!state.desktop;
    $('incToggle').checked = !!state.incognitoPref;
  }

  // ---------------------------------------------------------------
  // AURORA API (called by Rust via evaluateJavascript)
  // ---------------------------------------------------------------
  window.AURORA = {
    setState: function (s) {
      if (!s) return;
      var prevTheme = state.theme;
      state = s;
      renderBar();
      if (panelView === 'settings' && $('panel').classList.contains('on')) renderSettings();
      if (panelView === 'tabs' && $('panel').classList.contains('on')) renderTabs();
      if (state.theme !== prevTheme) document.body.style.background = 'transparent';
    },
    progress: function (p) { renderProgress(p); },
    setHistory: function (h) { history = (h && h.items) ? h.items : []; },
    thumb: function (id, b64) {
      thumbs[id] = b64;
      if (panelView === 'tabs' && $('panel').classList.contains('on')) renderTabs();
    },
    endThumbs: function () {},
    leftPanel: function () { localClose(); },
    toast: function (m) { toast(m); },
    // demo helpers
    _demoState: function () { return state; }
  };

  // ---------------------------------------------------------------
  // events from the user
  // ---------------------------------------------------------------
  $('tabsBtn').addEventListener('click', function () { showPanel('tabs'); });
  $('menuBtn').addEventListener('click', function () {
    if ($('sheet').classList.contains('on')) { overlay(false); return; }
    $('panel').classList.remove('on');
    $('sheet').classList.add('on');
    $('backdrop').classList.add('on');
    if (!overlayOn) { overlayOn = true; send({ c: 'overlay', on: 1 }); }
    $('suggest').classList.remove('on');
    $('omni').classList.remove('focused');
    $('url').blur();
  });
  $('backdrop').addEventListener('click', function () { overlay(false); });
  $('panelBack').addEventListener('click', function () { overlay(false); });

  var url = $('url');
  url.addEventListener('focus', function () {
    $('omni').classList.add('focused');
    $('backdrop').classList.add('on');
    if (!overlayOn) { overlayOn = true; send({ c: 'overlay', on: 1 }); }
    url.value = '';
    url.placeholder = state.host && !state.newtab ? state.host : 'Search or type a URL';
    renderSuggest('');
  });
  url.addEventListener('input', function () { renderSuggest(url.value); });
  url.addEventListener('keydown', function (e) {
    if (e.key === 'Enter') submitOmni();
  });
  $('clearBtn').addEventListener('click', function () {
    url.value = '';
    url.focus();
    renderSuggest('');
  });

  document.addEventListener('click', function (e) {
    var t = e.target.closest ? e.target.closest('[data-act]') : null;
    if (!t) return;
    var act = t.getAttribute('data-act');
    if (act === 'newtab') { send({ c: 'newtab' }); overlay(false); }
    else if (act === 'incognito') { send({ c: 'newtab', inc: 1 }); overlay(false); toast('Incognito tab'); }
    else if (act === 'history') { showPanel('history'); }
    else if (act === 'settings') { showPanel('settings'); }
    else if (act === 'desktop') {
      send({ c: 'desktop', on: !state.desktop });
      toast(state.desktop ? 'Mobile UA' : 'Desktop UA');
    }
    else if (act === 'reload') { send({ c: 'reload' }); overlay(false); }
    else if (act === 'home') { send({ c: 'home' }); overlay(false); }
    else if (act === 'share') {
      var at = activeTab();
      if (at && at.url) {
        if (navigator.clipboard) navigator.clipboard.writeText(at.url).catch(function () {});
        toast('Link copied');
      }
      overlay(false);
    }
    else if (act === 'clearcookies') { send({ c: 'clearcookies' }); toast('Data cleared'); }
    else if (act === 'clearhistory') { send({ c: 'clearhistory' }); toast('History cleared'); }
  });

  document.querySelectorAll('.swatch').forEach(function (s) {
    s.addEventListener('click', function () {
      var th = s.getAttribute('data-theme');
      send({ c: 'theme', name: th });
      state.theme = th;
      document.getElementById('app').setAttribute('data-theme', th);
      renderSettings();
    });
  });
  document.querySelectorAll('#engineSeg button').forEach(function (b) {
    b.addEventListener('click', function () {
      var e = b.getAttribute('data-engine');
      send({ c: 'engine', name: e });
      state.engine = e;
      renderSettings();
      toast('Search: ' + b.textContent);
    });
  });
  $('homeSave').addEventListener('click', function () {
    send({ c: 'homepage', url: $('homeInput').value });
    toast('Homepage saved');
  });
  $('desktopToggle').addEventListener('change', function () {
    send({ c: 'desktop', on: $('desktopToggle').checked });
  });
  $('incToggle').addEventListener('change', function () {
    send({ c: 'incognitoPref', on: $('incToggle').checked });
  });
  $('panelAction').addEventListener('click', function () {
    if (panelView === 'history') { send({ c: 'clearhistory' }); }
  });

  // ---------------------------------------------------------------
  // boot
  // ---------------------------------------------------------------
  renderBar();
  send({ c: 'ready' });

  // ---------------------------------------------------------------
  // demo mode (plain desktop browser preview)
  // ---------------------------------------------------------------
  function demoHandle(o) {
    if (o.c === 'ready') {
      window.AURORA.setState({
        active: 1, theme: 'aurora', engine: 'google', homepage: '',
        desktop: false, incognitoPref: false, host: '', secure: false,
        newtab: true, canBack: false, loading: false,
        tabs: [
          { id: 1, title: 'New tab', url: 'file:///android_asset/newtab.html', inc: false, loading: false },
          { id: 2, title: 'Rust programming language', url: 'https://rust-lang.org', inc: false, loading: false },
          { id: 3, title: 'Private browsing', url: 'https://duckduckgo.com', inc: true, loading: false }
        ]
      });
      window.AURORA.setHistory({ items: [
        { u: 'https://rust-lang.org', t: 'Rust programming language', ts: Date.now() / 1000 - 400 },
        { u: 'https://github.com', t: 'GitHub', ts: Date.now() / 1000 - 9000 },
        { u: 'https://docs.rs/serde', t: 'serde — Rust', ts: Date.now() / 1000 - 90000 }
      ]});
      state.active = 2; state.host = 'rust-lang.org'; state.secure = true; state.newtab = false;
      window.AURORA.setState(window.AURORA._demoState());
    } else if (o.c === 'navigate') {
      toast('Would open: ' + o.q);
    } else if (o.c === 'theme') {
      // already applied locally
    } else if (o.c === 'switcher') {
      // thumbs for demo
      window.AURORA.thumb(1, ''); window.AURORA.thumb(2, ''); window.AURORA.thumb(3, '');
    }
  }
})();
