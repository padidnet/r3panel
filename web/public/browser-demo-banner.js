// Shared non-dismissible browser-demo banner used by the PHP-WASM demos and
// copied into the r3panel browser demo. Reads window.__BROWSER_DEMO_BANNER__
// set by the template build (or the demo HTML).
(function () {
  var config = window.__BROWSER_DEMO_BANNER__;
  if (!config || config.enabled === false) return;
  var BANNER_ID = "browser-demo-banner";
  var BANNER_HEIGHT = 40;
  var CSS = [
    "html.has-browser-demo-banner { --browser-demo-banner-height: 40px; }",
    "html.has-browser-demo-banner body { padding-top: var(--browser-demo-banner-height) !important; }",
    "html.has-browser-demo-banner .shell,",
    "html.has-browser-demo-banner .login-screen,",
    "html.has-browser-demo-banner .boot-screen,",
    "html.has-browser-demo-banner #at-adminer-root,",
    "html.has-browser-demo-banner .at-adminer,",
    "html.has-browser-demo-banner .at-login-shell { min-height: calc(100vh - var(--browser-demo-banner-height)) !important; }",
    "html.has-browser-demo-banner .app-header,",
    "html.has-browser-demo-banner .at-adminer-header { top: var(--browser-demo-banner-height) !important; }",
    "html.has-browser-demo-banner .demo-loader { top: var(--browser-demo-banner-height) !important; }",
    "html.has-browser-demo-banner .at-sidebar { top: calc(80px + var(--browser-demo-banner-height)) !important; height: calc(100vh - 100px - var(--browser-demo-banner-height)) !important; max-height: calc(100vh - 100px - var(--browser-demo-banner-height)) !important; }",
    "html.has-browser-demo-banner .at-skip-link { top: calc(8px + var(--browser-demo-banner-height)) !important; }",
    "@media (max-width: 900px) {",
    "  html.has-browser-demo-banner .at-sidebar { top: calc(72px + var(--browser-demo-banner-height)) !important; height: calc(100vh - 84px - var(--browser-demo-banner-height)) !important; max-height: none !important; }",
    "  html.has-browser-demo-banner .at-sidebar-backdrop { inset: calc(60px + var(--browser-demo-banner-height)) 0 0 0 !important; }",
    "}",
    "#" + BANNER_ID + " {",
    "  position: fixed; top: 0; left: 0; right: 0; height: " + BANNER_HEIGHT + "px; z-index: 2147483647;",
    "  display: flex; align-items: center; gap: 10px; padding: 0 14px; margin: 0; box-sizing: border-box;",
    "  background: linear-gradient(90deg, #0f172a 0%, #1e293b 100%);",
    "  border-bottom: 1px solid rgba(148, 163, 184, 0.45);",
    "  box-shadow: 0 2px 14px rgba(2, 6, 23, 0.45);",
    "  color: #e2e8f0; text-align: left; white-space: nowrap; overflow: hidden;",
    "  font: 600 12.5px/1.2 ui-sans-serif, system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif;",
    "  -webkit-font-smoothing: antialiased;",
    "}",
    "#" + BANNER_ID + " * { box-sizing: border-box; }",
    "#" + BANNER_ID + " .bdb-badge {",
    "  flex: 0 0 auto; padding: 3px 7px; border-radius: 999px; background: #38bdf8; color: #082f49;",
    "  font-size: 10px; font-weight: 800; letter-spacing: 0.08em; line-height: 1.2; text-transform: uppercase;",
    "}",
    "#" + BANNER_ID + " .bdb-title { flex: 0 0 auto; color: #f8fafc; font-weight: 750; }",
    "#" + BANNER_ID + " .bdb-sep { flex: 0 0 auto; color: #64748b; }",
    "#" + BANNER_ID + " .bdb-text { min-width: 0; overflow: hidden; text-overflow: ellipsis; color: #cbd5e1; font-weight: 500; }",
    "#" + BANNER_ID + " .bdb-state {",
    "  margin-left: auto; display: inline-flex; align-items: center; gap: 6px; flex: 0 0 auto;",
    "  color: #86efac; font-size: 11.5px; font-weight: 650;",
    "}",
    "#" + BANNER_ID + " .bdb-state::before {",
    "  content: ''; width: 7px; height: 7px; border-radius: 50%; background: currentColor;",
    "  box-shadow: 0 0 0 3px rgba(134, 239, 172, 0.2);",
    "}",
    "#" + BANNER_ID + " .bdb-state[data-tone='warn'] { color: #fbbf24; }",
    "#" + BANNER_ID + " .bdb-state[data-tone='warn']::before { box-shadow: 0 0 0 3px rgba(251, 191, 36, 0.2); }",
    "@media (max-width: 720px) {",
    "  #" + BANNER_ID + " { padding: 0 10px; gap: 7px; font-size: 11.5px; }",
    "  #" + BANNER_ID + " .bdb-text { display: none; }",
    "  #" + BANNER_ID + " .bdb-state { font-size: 10.5px; }",
    "}",
  ].join("\n");

  function ensureMounted() {
    var existing = document.getElementById(BANNER_ID);
    if (existing) return existing;
    if (!document.body) return null;
    if (!document.getElementById("browser-demo-banner-style")) {
      var style = document.createElement("style");
      style.id = "browser-demo-banner-style";
      style.textContent = CSS;
      (document.head || document.documentElement).appendChild(style);
    }
    var el = document.createElement("div");
    el.id = BANNER_ID;
    el.setAttribute("role", "region");
    el.setAttribute("aria-label", "Browser demo notice");
    el.setAttribute("data-browser-demo-banner", "non-dismissible");

    var badge = document.createElement("span");
    badge.className = "bdb-badge";
    badge.textContent = config.badge || "Demo";
    el.appendChild(badge);

    var title = document.createElement("strong");
    title.className = "bdb-title";
    title.textContent = config.title || "Browser demo";
    el.appendChild(title);

    var sep = document.createElement("span");
    sep.className = "bdb-sep";
    sep.setAttribute("aria-hidden", "true");
    sep.textContent = "\u00b7";
    el.appendChild(sep);

    var text = document.createElement("span");
    text.className = "bdb-text";
    text.textContent = config.text || "Runs locally in your browser \u2014 changes persist across reloads.";
    el.appendChild(text);

    var state = document.createElement("span");
    state.className = "bdb-state";
    state.id = BANNER_ID + "-state";
    state.textContent = config.state || "Saved in this browser";
    el.appendChild(state);

    document.body.appendChild(el);
    document.documentElement.classList.add("has-browser-demo-banner");

    if (typeof MutationObserver !== "undefined") {
      var observer = new MutationObserver(function () {
        if (!document.getElementById(BANNER_ID) && document.body) document.body.appendChild(el);
      });
      observer.observe(document.body, { childList: true });
    }
    return el;
  }

  function setState(text, tone) {
    var state = document.getElementById(BANNER_ID + "-state");
    if (state) {
      state.textContent = text;
      state.setAttribute("data-tone", tone === "warn" ? "warn" : "ok");
    }
  }

  window.BrowserDemoBanner = {
    ensure: ensureMounted,
    setState: setState,
  };

  if (document.body) ensureMounted();
  else document.addEventListener("DOMContentLoaded", ensureMounted, { once: true });
})();
