/* Aurora start page */
(function () {
  'use strict';
  var demo = (typeof window.Aurora === 'undefined' || !window.Aurora);
  function send(o) {
    if (!demo) { try { window.Aurora.post(JSON.stringify(o)); } catch (e) {} }
  }
  var $ = function (id) { return document.getElementById(id); };

  // clock
  function tick() {
    var d = new Date();
    var hh = String(d.getHours()).padStart(2, '0');
    var mm = String(d.getMinutes()).padStart(2, '0');
    $('time').textContent = hh + ':' + mm;
    $('date').textContent = d.toLocaleDateString(undefined, {
      weekday: 'long', month: 'long', day: 'numeric'
    });
  }
  tick();
  setInterval(tick, 15000);

  // search
  $('searchForm').addEventListener('submit', function (e) {
    e.preventDefault();
    var q = $('q').value;
    if (!q.trim()) return;
    send({ c: 'navigate', q: q });
    $('q').value = '';
    $('q').blur();
  });

  // top sites
  document.querySelectorAll('.site').forEach(function (a) {
    a.addEventListener('click', function () {
      send({ c: 'navigate', q: a.getAttribute('data-url') });
    });
  });

  // state from the Rust core (theme, incognito, engine…)
  window.AURORA = {
    setState: function (s) {
      if (!s) return;
      var root = $('nt');
      var at = null;
      (s.tabs || []).forEach(function (t) { if (t.id === s.active) at = t; });
      var inc = !!(at && at.inc) || !!s.incognitoPref;
      root.setAttribute('data-theme', inc ? 'incognito' : (s.theme || 'aurora'));
      $('incPill').classList.toggle('hidden', !inc);
      var eng = s.engine || 'google';
      var ph = {
        google: 'Search Google', duckduckgo: 'Search DuckDuckGo',
        bing: 'Search Bing', startpage: 'Search Startpage'
      }[eng] || 'Search the web';
      $('q').placeholder = ph;
    },
    progress: function () {},
    setHistory: function () {},
    thumb: function () {},
    endThumbs: function () {},
    leftPanel: function () {},
    toast: function () {}
  };

  send({ c: 'ready' });
})();
