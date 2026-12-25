import { branding } from "../lib/branding";

export function Logo(props: { class?: string }) {
  return (
    <img
      class={props.class}
      src={branding().logo}
      alt=""
      aria-hidden="true"
      draggable={false}
    />
  );
}
