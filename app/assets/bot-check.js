// Shows the Cloudflare check only once someone starts typing in the form it
// protects, and loads Cloudflare's script only then.
(function () {
  var loading = false, queue = [];
  function draw(el) {
    window.turnstile.render(el, { sitekey: el.dataset.sitekey, action: el.dataset.action, theme: "auto", size: "flexible" });
  }
  function show(el) {
    if (el.dataset.shown) return;
    el.dataset.shown = "1";
    if (window.turnstile) return draw(el);
    queue.push(el);
    if (loading) return;
    loading = true;
    var script = document.createElement("script");
    script.src = window.__pgBotCheckApi + "?render=explicit";
    // Cloudflare's ready() refuses scripts added this way; by onload the API exists.
    script.onload = function () { queue.forEach(draw); queue = []; };
    script.onerror = function () { loading = false; queue.forEach(function (el) { delete el.dataset.shown; }); queue = []; };
    document.head.appendChild(script);
  }
  window.__pgBotCheckApi = document.currentScript.dataset.api;
  document.querySelectorAll(".bot-check").forEach(function (el) {
    var form = el.closest("form");
    if (!form) return;
    form.addEventListener("input", function () { show(el); });
    // A browser that fills the field in and submits at once still gets the check.
    form.addEventListener("submit", function (event) {
      if (!el.dataset.shown) { event.preventDefault(); show(el); }
    });
  });
})();
