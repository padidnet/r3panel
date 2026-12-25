import { Show, onCleanup, onMount, type JSX } from "solid-js";
import { Portal } from "solid-js/web";

export function Modal(props: {
  open: boolean;
  title: string;
  onClose: () => void;
  children: JSX.Element;
  wide?: boolean;
}) {
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape" && props.open) {
      props.onClose();
    }
  };
  onMount(() => document.addEventListener("keydown", onKeyDown));
  onCleanup(() => document.removeEventListener("keydown", onKeyDown));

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
            class={`modal${props.wide ? " modal-wide" : ""}`}
            role="dialog"
            aria-modal="true"
            aria-label={props.title}
          >
            <header class="modal-header">
              <h2>{props.title}</h2>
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
