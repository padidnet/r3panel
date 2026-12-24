import { Show, createEffect, createSignal, on } from "solid-js";
import { gravatarUrl } from "../lib/gravatar";
export function Avatar(props: {
  email?: string;
  name: string;
  size?: "md" | "lg";
}) {
  const [failed, setFailed] = createSignal(false);
  const initial = () => (props.name.trim().slice(0, 1) || "?").toUpperCase();
  const source = () =>
    props.email && !failed() ? gravatarUrl(props.email, props.size === "lg" ? 80 : 64) : "";

  createEffect(
    on(
      () => props.email,
      () => setFailed(false),
    ),
  );

  return (
    <span class={`user-avatar${props.size === "lg" ? " user-avatar-lg" : ""}`} aria-hidden="true">
      <Show when={source()} fallback={initial()}>
        {(url) => (
          <img
            src={url()}
            alt=""
            loading="lazy"
            referrerpolicy="no-referrer"
            onError={() => setFailed(true)}
          />
        )}
      </Show>
    </span>
  );
}
