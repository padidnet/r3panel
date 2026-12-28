import { For, Show, createResource, createSignal, onCleanup, onMount } from "solid-js";
import { Modal } from "./ui/Modal";
import { Badge, ErrorBanner } from "./ui/Feedback";
import { Button } from "./ui/Button";
import { BellIcon } from "./ui/Icons";
import { toast } from "./ui/Toast";
import { api, apiErrorMessage } from "../lib/api";
import { formatDate, stateTone } from "../lib/format";
import type { AppNotification } from "../lib/types";

export function NotificationBell() {
  const [items, itemsActions] = createResource(() => api.get<AppNotification[]>("/v1/auth/notifications"));
  const [open, setOpen] = createSignal(false);
  const unread = () => (items() ?? []).filter((item) => item.read_at === null).length;

  onMount(() => {
    const refreshWhenVisible = () => {
      if (document.visibilityState === "visible") void itemsActions.refetch();
    };
    window.addEventListener("focus", refreshWhenVisible);
    document.addEventListener("visibilitychange", refreshWhenVisible);
    onCleanup(() => {
      window.removeEventListener("focus", refreshWhenVisible);
      document.removeEventListener("visibilitychange", refreshWhenVisible);
    });
  });

  async function markRead(id?: number): Promise<void> {
    try {
      await api.post("/v1/auth/notifications/read", id === undefined ? { all: true } : { id });
      await itemsActions.refetch();
    } catch (failure) {
      toast.error(apiErrorMessage(failure));
    }
  }

  return (
    <>
      <button
        type="button"
        class="icon-button notification-bell"
        aria-label={unread() > 0 ? `Notifications (${unread()} unread)` : "Notifications"}
        onClick={() => {
          setOpen(true);
          void itemsActions.refetch();
        }}
      >
        <BellIcon />
        <Show when={unread() > 0}>
          <span class="notification-badge">{unread() > 99 ? "99+" : unread()}</span>
        </Show>
      </button>
      <Modal
        open={open()}
        title={unread() > 0 ? `Notifications (${unread()} unread)` : "Notifications"}
        size="lg"
        onClose={() => setOpen(false)}
      >
        <div class="stack">
          <div class="modal-actions">
            <Button
              type="button"
              size="sm"
              variant="secondary"
              onClick={() => void itemsActions.refetch()}
            >
              Refresh
            </Button>
            <Button
              type="button"
              size="sm"
              variant="secondary"
              disabled={unread() === 0}
              onClick={() => void markRead()}
            >
              Mark all read
            </Button>
          </div>
          <Show when={items.error}>
            <ErrorBanner message={apiErrorMessage(items.error)} />
          </Show>
          <Show when={!items.loading && (items()?.length ?? 0) === 0}>
            <p class="hint">No notifications yet.</p>
          </Show>
          <Show when={items()}>
            {(rows) => (
              <div class="stack">
                <For each={rows()}>
                  {(item) => (
                    <div class={`notice notification-item${item.read_at === null ? " notification-unread" : ""}`}>
                      <div class="inline-badges">
                        <Badge tone={item.severity === "error" ? "danger" : item.severity === "warning" ? "warn" : "info"}>
                          {item.severity}
                        </Badge>
                        <Badge tone="neutral">{item.category}</Badge>
                        <span class="hint">{formatDate(item.created_at)}</span>
                        <Show when={item.read_at === null}>
                          <Badge tone={stateTone("pending")}>unread</Badge>
                        </Show>
                      </div>
                      <span>{item.message}</span>
                      <Show when={item.read_at === null}>
                        <div class="modal-actions">
                          <Button type="button" size="sm" variant="secondary" onClick={() => void markRead(item.id)}>
                            Mark read
                          </Button>
                        </div>
                      </Show>
                    </div>
                  )}
                </For>
              </div>
            )}
          </Show>
        </div>
      </Modal>
    </>
  );
}
