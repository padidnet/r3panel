import { For, createSignal } from "solid-js";

type ToastTone = "success" | "error" | "info";

interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

const [toasts, setToasts] = createSignal<ToastItem[]>([]);
let nextId = 1;

function dismiss(id: number): void {
  setToasts(toasts().filter((item) => item.id !== id));
}

function push(message: string, tone: ToastTone): void {
  const id = nextId++;
  setToasts([...toasts(), { id, message, tone }]);
  window.setTimeout(() => dismiss(id), 5000);
}

export const toast = {
  success(message: string): void {
    push(message, "success");
  },
  error(message: string): void {
    push(message, "error");
  },
  info(message: string): void {
    push(message, "info");
  },
};

export function ToastHost() {
  return (
    <div class="toast-host" aria-live="polite" aria-atomic="false">
      <For each={toasts()}>
        {(item) => (
          <div class={`toast toast-${item.tone}`} role="status">
            <span>{item.message}</span>
            <button
              type="button"
              class="toast-close"
              aria-label="Dismiss notification"
              onClick={() => dismiss(item.id)}
            >
              ×
            </button>
          </div>
        )}
      </For>
    </div>
  );
}
