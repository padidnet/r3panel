import { Show, createEffect, onCleanup, onMount, type JSX } from "solid-js";
import { Portal } from "solid-js/web";

export function Modal(props: {
  open: boolean;
  title: string;
  onClose: () => void;
  children: JSX.Element;
  wide?: boolean;
  size?: "sm" | "md" | "lg" | "xl";
  kicker?: string;
}) {
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape" && props.open) {
      props.onClose();
    }
  };
  onMount(() => document.addEventListener("keydown", onKeyDown));
  onCleanup(() => document.removeEventListener("keydown", onKeyDown));

  createEffect(() => {
    if (props.open) {
      const previous = document.body.style.overflow;
      document.body.style.overflow = "hidden";
      onCleanup(() => {
        document.body.style.overflow = previous;
      });
    }
  });

  const sizeClass = () => {
    const size = props.size ?? (props.wide ? "lg" : "md");
    return ` modal-${size}`;
  };

  return (
    <Portal>
      <Show when={props.open}>
        <div
          class="modal-backdrop"
          onMouseDown={(event) => {
            if (event.target === event.currentTarget) props.onClose();
          }}
        >
          <div
            class={`modal${sizeClass()}`}
            role="dialog"
            aria-modal="true"
            aria-label={props.title}
          >
            <header class="modal-header">
              <div class="modal-title-group">
                <Show when={props.kicker}>
                  <span class="modal-kicker">{props.kicker}</span>
                </Show>
                <h2>{props.title}</h2>
              </div>
              <button type="button" class="icon-button" aria-label="Close dialog" onClick={props.onClose}>
                ×
              </button>
            </header>
            <div class="modal-body">{props.children}</div>
          </div>
        </div>
      </Show>
    </Portal>
  );
}
