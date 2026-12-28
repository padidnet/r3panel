import { render } from "solid-js/web";
import { App } from "../src/app";
import { initTheme } from "../src/lib/theme";
import "../src/tokens.css";
import "../src/styles.css";
import "./loader.css";
import { startDemo } from "./runtime";

initTheme();

async function main(): Promise<void> {
  const loader = document.getElementById("demo-loader");
  try {
    await startDemo();
    const root = document.getElementById("root");
    if (!root) throw new Error("r3panel: missing #root element");
    loader?.setAttribute("hidden", "");
    render(() => <App />, root);
  } catch (error) {
    console.error("[r3panel demo]", error);
    document.getElementById("demo-loader")?.removeAttribute("hidden");
  }
}

void main();
