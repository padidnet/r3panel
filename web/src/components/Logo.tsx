import { brandLogoForRole } from "../lib/branding";
import type { PanelRole } from "../lib/role";

export function Logo(props: { class?: string; role?: PanelRole }) {
  return (
    <img
      class={props.class}
      src={brandLogoForRole(props.role)}
      alt=""
      aria-hidden="true"
      draggable={false}
    />
  );
}
