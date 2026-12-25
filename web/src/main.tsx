import { render } from "solid-js/web";
import { App } from "./app";
import { initTheme } from "./lib/theme";
import "./tokens.css";
import "./styles.css";

initTheme();

const root = document.getElementById("root");
if (!root) {
  throw new Error("r3panel: missing #root element");
}

render(() => <App />, root);
