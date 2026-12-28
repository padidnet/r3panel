// Shared non-dismissible browser-demo banner used by the PHP-WASM demos and
// copied into the r3panel browser demo. Reads window.__BROWSER_DEMO_BANNER__
// set by the template build (or the demo HTML).
(function () {
  var config = window.__BROWSER_DEMO_BANNER__;
  if (!config || config.enabled === false) return;
  var BANNER_ID = "browser-demo-banner";
  var BANNER_HEIGHT = 40;
  var GITHUB_ICON = '<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61-.546-1.387-1.333-1.756-1.333-1.756-1.089-.745.083-.729.083-.729 1.205.084 1.839 1.237 1.839 1.237 1.07 1.834 2.807 1.304 3.492.997.107-.775.418-1.305.762-1.604-2.665-.305-5.467-1.334-5.467-5.931 0-1.311.469-2.381 1.236-3.221-.124-.303-.535-1.524.117-3.176 0 0 1.008-.322 3.301 1.23.957-.266 1.983-.399 3.003-.404 1.02.005 2.047.138 3.006.404 2.291-1.552 3.297-1.23 3.297-1.23.653 1.653.242 2.874.118 3.176.77.84 1.235 1.91 1.235 3.221 0 4.609-2.807 5.624-5.479 5.921.43.372.823 1.102.823 2.222 0 1.606-.015 2.898-.015 3.293 0 .322.216.694.825.576C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"/></svg>';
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
    "  background: #111827; border-bottom: 1px solid #334155;",
    "  color: #e2e8f0; text-align: left; white-space: nowrap; overflow: hidden;",
    "  font: 600 12.5px/1.2 ui-sans-serif, system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif;",
    "  -webkit-font-smoothing: antialiased;",
    "}",
    "#" + BANNER_ID + " * { box-sizing: border-box; }",
    "#" + BANNER_ID + " .bdb-badge {",
    "  flex: 0 0 auto; padding: 3px 7px; border-radius: 4px; background: #38bdf8; color: #082f49;",
    "  font-size: 10px; font-weight: 800; letter-spacing: 0.08em; line-height: 1.2; text-transform: uppercase;",
    "}",
    "#" + BANNER_ID + " .bdb-title { flex: 0 0 auto; color: #f8fafc; font-weight: 700; }",
    "#" + BANNER_ID + " .bdb-sep { flex: 0 0 auto; color: #64748b; }",
    "#" + BANNER_ID + " .bdb-text { min-width: 0; overflow: hidden; text-overflow: ellipsis; color: #cbd5e1; font-weight: 500; }",
    "#" + BANNER_ID + " .bdb-source {",
    "  margin-left: auto; display: inline-flex; align-items: center; gap: 6px; flex: 0 0 auto;",
    "  padding: 5px 9px; border: 1px solid #334155; border-radius: 6px; background: #1f2937;",
    "  color: #f8fafc; font-size: 11.5px; font-weight: 650; text-decoration: none; cursor: pointer;",
    "}",
    "#" + BANNER_ID + " .bdb-source:hover, #" + BANNER_ID + " .bdb-source:focus-visible {",
    "  background: #334155; border-color: #475569; color: #ffffff; text-decoration: none; outline: none;",
    "}",
    "#" + BANNER_ID + " .bdb-source:focus-visible { box-shadow: 0 0 0 2px #38bdf8; }",
    "#" + BANNER_ID + " .bdb-source svg { width: 14px; height: 14px; flex: 0 0 14px; display: block; }",
    "@media (max-width: 720px) {",
    "  #" + BANNER_ID + " { padding: 0 10px; gap: 7px; font-size: 11.5px; }",
    "  #" + BANNER_ID + " .bdb-title { min-width: 0; overflow: hidden; text-overflow: ellipsis; }",
    "  #" + BANNER_ID + " .bdb-sep, #" + BANNER_ID + " .bdb-text { display: none; }",
    "  #" + BANNER_ID + " .bdb-source { padding: 4px 7px; font-size: 11px; }",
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

    var source = document.createElement("a");
    source.className = "bdb-source";
    source.id = BANNER_ID + "-source";
    source.href = config.repoUrl || "https://github.com";
    source.target = "_blank";
    source.rel = "noopener noreferrer";
    source.setAttribute("aria-label", "View source code on GitHub");
    source.innerHTML = GITHUB_ICON + "<span>Source Code</span>";
    el.appendChild(source);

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

  window.BrowserDemoBanner = { ensure: ensureMounted };
  if (document.body) ensureMounted();
  else document.addEventListener("DOMContentLoaded", ensureMounted, { once: true });
})();
