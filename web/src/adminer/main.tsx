import { render } from "solid-js/web";
import "../tokens.css";
import "./adminer.css";
import { AdminerApp } from "./App";
import { prepareModel } from "./adapter";
import {
  capturePageNonce,
  eligibleLink,
  executeBodyScripts,
  fetchPage,
  isAdminerUrl,
  markBaseGlobalsReady,
  replaceBody,
} from "./nav";

let disposeRoot: (() => void) | null = null;
let mountNode: HTMLDivElement | null = null;
let navSeq = 0;

function unmountShell(): void {
  if (disposeRoot) {
    disposeRoot();
    disposeRoot = null;
  }
  if (mountNode) {
    mountNode.remove();
    mountNode = null;
  }
}

function mountShell(): void {
  const model = prepareModel(softNavigate);
  if (!model) return;
  mountNode = document.createElement("div");
  mountNode.id = "r3-adminer-root";
  document.body.appendChild(mountNode);
  disposeRoot = render(() => <AdminerApp model={model} />, mountNode);
}

function finishNavigation(seq: number): void {
  if (seq === navSeq) document.documentElement.classList.remove("r3-navigating");
}

function softNavigate(url: string, opts: { push?: boolean; scroll?: number } = {}): void {
  const seq = ++navSeq;
  document.documentElement.classList.add("r3-navigating");
  fetchPage(url)
    .then((page) => {
      if (seq !== navSeq) return;
      if (!page.ok || !page.html) {
        location.href = url;
        return;
      }
      let finalUrl: URL;
      try {
        finalUrl = new URL(page.url);
      } catch {
        location.href = url;
        return;
      }
      if (!isAdminerUrl(finalUrl)) {
        location.href = url;
        return;
      }
      const doc = new DOMParser().parseFromString(page.html, "text/html");
      if (!doc.getElementById("content") || !doc.getElementById("foot")) {
        location.href = finalUrl.href;
        return;
      }
      if (opts.push) {
        try {
          const currentState = Object.assign({}, history.state || {}, {
            r3Scroll: window.scrollY,
          });
          history.replaceState(currentState, "", location.href);
          history.pushState({ r3Scroll: opts.scroll || 0 }, "", finalUrl.href);
        } catch {
          // History API may be unavailable in hardened contexts.
        }
      }
      unmountShell();
      replaceBody(doc);
      document.title = doc.title;
      executeBodyScripts();
      mountShell();
      window.scrollTo(0, typeof opts.scroll === "number" ? opts.scroll : 0);
    })
    .catch(() => {
      if (seq === navSeq) location.href = url;
    })
    .finally(() => finishNavigation(seq));
}

function installNavigation(): void {
  document.addEventListener("click", (event) => {
    if (
      event.defaultPrevented ||
      event.button !== 0 ||
      event.metaKey ||
      event.ctrlKey ||
      event.shiftKey ||
      event.altKey
    ) {
      return;
    }
    const target = event.target instanceof Element ? event.target : null;
    const link = target ? target.closest("a[href]") : null;
    const url = eligibleLink(link);
    if (!url) return;
    if (url.href === location.href) {
      event.preventDefault();
      return;
    }
    event.preventDefault();
    softNavigate(url.href, { push: true, scroll: 0 });
  });

  const prefetch = (event: Event) => {
    const target = event.target instanceof Element ? event.target : null;
    const link = target ? target.closest("a[href]") : null;
    const url = eligibleLink(link);
    if (!url) return;
    fetchPage(url.href).catch(() => undefined);
  };
  document.addEventListener("pointerdown", prefetch);
  document.addEventListener("focusin", prefetch);

  window.addEventListener("popstate", (event) => {
    let url: URL;
    try {
      url = new URL(location.href);
    } catch {
      return;
    }
    if (!isAdminerUrl(url)) {
      location.reload();
      return;
    }
    const state = event.state as { r3Scroll?: number } | null;
    const scroll = state && typeof state.r3Scroll === "number" ? state.r3Scroll : 0;
    softNavigate(location.href, { push: false, scroll });
  });
}

function boot(): void {
  markBaseGlobalsReady();
  mountShell();
}

capturePageNonce();
installNavigation();
if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", boot, { once: true });
} else {
  boot();
}
