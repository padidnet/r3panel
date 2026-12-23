import { Show, createEffect, createSignal, on } from "solid-js";
import { Button } from "./Button";
import { Modal } from "./Modal";
import { ErrorBanner } from "./Feedback";
import { apiErrorMessage } from "../../lib/api";

export function ConfirmDialog(props: {
  open: boolean;
  title: string;
  message: string;
  confirmLabel?: string;
  danger?: boolean;
  onConfirm: () => Promise<void> | void;
  onClose: () => void;
}) {
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");

  createEffect(
    on(
      () => props.open,
      (open) => {
        if (open) {
          setBusy(false);
          setError("");
        }
      },
    ),
  );

  async function confirm(): Promise<void> {
    setBusy(true);
    setError("");
    try {
      await props.onConfirm();
      props.onClose();
    } catch (failure) {
      setError(apiErrorMessage(failure));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      open={props.open}
      title={props.title}
      onClose={() => {
        if (!busy()) props.onClose();
      }}
    >
      <div class="confirm-body">
        <p>{props.message}</p>
        <Show when={error()}>
          <ErrorBanner message={error()} />
        </Show>
        <div class="modal-actions">
          <Button type="button" variant="secondary" onClick={props.onClose} disabled={busy()}>
            Cancel
          </Button>
          <Button
            type="button"
            variant={props.danger ? "danger" : "primary"}
            loading={busy()}
            onClick={() => void confirm()}
          >
            {props.confirmLabel ?? "Confirm"}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
