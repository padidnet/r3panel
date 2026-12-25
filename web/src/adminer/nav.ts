export interface FetchResult {
  ok: boolean;
  url: string;
  html: string;
}

const prefetchCache = new Map<string, { time: number; promise: Promise<FetchResult> }>();
const loadedExternalScripts = new Set<string>();
let baseGlobalsReady = false;
let pageNonce = "";

export function markBaseGlobalsReady(): void {
  baseGlobalsReady = true;
}

export function capturePageNonce(): void {
  const current = document.currentScript;
  if (current instanceof HTMLScriptElement && current.nonce) {
    pageNonce = current.nonce;
    return;
  }
  const source = document.querySelector<HTMLScriptElement>("script[nonce]");
  pageNonce = source ? source.nonce || source.getAttribute("nonce") || "" : "";
}

export function isAdminerUrl(url: URL): boolean {
  const base = location.pathname.substring(0, location.pathname.lastIndexOf("/") + 1);
  return url.origin === location.origin && url.pathname.startsWith(base);
}

export function eligibleLink(link: Element | null): URL | null {
  if (!link || link.tagName !== "A") return null;
  const anchor = link as HTMLAnchorElement;
  if (anchor.target && anchor.target !== "_self") return null;
  if (
    anchor.hasAttribute("download") ||
    anchor.hasAttribute("onclick") ||
    anchor.hasAttribute("data-onclick")
  ) {
    return null;
  }
  const href = anchor.getAttribute("href");
  if (!href || href.startsWith("#") || /^(javascript|mailto|tel):/i.test(href)) return null;
  let url: URL;
  try {
    url = new URL(anchor.href, location.href);
  } catch {
    return null;
  }
  if (!isAdminerUrl(url)) return null;
  if (url.pathname === location.pathname && url.search === location.search && url.hash) {
    return null;
  }
  return url;
}

export function fetchPage(url: string): Promise<FetchResult> {
  const now = Date.now();
  const cached = prefetchCache.get(url);
  if (cached && now - cached.time < 10_000) return cached.promise;
  for (const [key, entry] of prefetchCache) {
    if (now - entry.time > 10_000) prefetchCache.delete(key);
  }
  const promise = fetch(url, {
    credentials: "same-origin",
    headers: { "X-Requested-With": "r3panel-adminer" },
  })
    .then(async (response) => {
      const type = response.headers.get("content-type") || "";
      if (!response.ok || !type.includes("text/html")) {
        return { ok: false, url: response.url || url, html: "" };
      }
      return { ok: true, url: response.url || url, html: await response.text() };
    })
    .catch((error) => {
      prefetchCache.delete(url);
      throw error;
    });
  prefetchCache.set(url, { time: now, promise });
  return promise;
}

function buildExternalScript(old: HTMLScriptElement): HTMLScriptElement {
  const external = document.createElement("script");
  for (const attr of Array.from(old.attributes)) {
    if (attr.name.toLowerCase() === "nonce") continue;
    try {
      external.setAttribute(attr.name, attr.value);
    } catch {
      // Ignore non-cloneable attributes.
    }
  }
  external.src = old.src;
  external.async = false;
  external.nonce = pageNonce;
  return external;
}

function rewriteInlineScript(source: string): string {
  if (source.includes("const offlineMessage") && baseGlobalsReady) return "";
  if (source.includes("indexColumns") && /^const indexColumns\s*=/m.test(source)) {
    const parsed = source.match(
      /^const indexColumns\s*=\s*([\s\S]*);\s*selectFieldChange\.call\(([\s\S]*)\);\s*$/m,
    );
    if (parsed) {
      return (
        "(function(){var v=" +
        parsed[1] +
        ';try{if(typeof indexColumns!=="undefined"&&indexColumns&&typeof indexColumns==="object"){' +
        "for(var k in indexColumns)delete indexColumns[k];for(var n in v)indexColumns[n]=v[n];" +
        "}else{window.indexColumns=v;}}catch(e){window.indexColumns=v;}" +
        "selectFieldChange.call(" +
        parsed[2] +
        ");})();"
      );
    }
    return "(function(){\n" + source + "\n})();";
  }
  if (/^(?:const|let)\s+/m.test(source)) {
    return (
      "(function(){\n" +
      source.replace(/^((?:const|let)\s+)(?=[A-Za-z_$])/gm, "var ") +
      "\n})();"
    );
  }
  return source;
}

export function executeBodyScripts(): void {
  const scripts = Array.from(document.body.querySelectorAll("script"));
  for (const old of scripts) {
    if (!old.parentNode) continue;
    if (old.src) {
      if (loadedExternalScripts.has(old.src)) {
        old.parentNode.removeChild(old);
        continue;
      }
      loadedExternalScripts.add(old.src);
      old.parentNode.replaceChild(buildExternalScript(old), old);
      continue;
    }
    const inline = document.createElement("script");
    for (const attr of Array.from(old.attributes)) {
      if (attr.name.toLowerCase() === "nonce") continue;
      try {
        inline.setAttribute(attr.name, attr.value);
      } catch {
        // Ignore non-cloneable attributes.
      }
    }
    inline.nonce = pageNonce;
    const source = old.textContent || "";
    if (source.includes("const offlineMessage") && baseGlobalsReady) {
      old.parentNode.removeChild(old);
      continue;
    }
    const rewritten = rewriteInlineScript(source);
    if (!rewritten) {
      old.parentNode.removeChild(old);
      continue;
    }
    inline.textContent = rewritten;
    old.parentNode.replaceChild(inline, old);
  }
}

export function replaceBody(doc: Document): void {
  const cleanClass = (doc.body.className || "")
    .split(/\s+/)
    .filter((name) => name && !name.startsWith("r3-"))
    .join(" ");
  document.body.className = cleanClass;
  while (document.body.firstChild) document.body.removeChild(document.body.firstChild);
  const fragment = document.createDocumentFragment();
  for (const child of Array.from(doc.body.childNodes)) {
    fragment.appendChild(document.importNode(child, true));
  }
  document.body.appendChild(fragment);
}
