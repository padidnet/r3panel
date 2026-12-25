import { For, Show, createEffect, createSignal, on, type JSX } from "solid-js";
import { Button } from "./Button";
import { Modal } from "./Modal";
import { Field, Select, TextInput, Textarea } from "./Inputs";
import { Checkbox } from "./Inputs";
import { ErrorBanner } from "./Feedback";
import { apiErrorMessage } from "../../lib/api";

export interface FieldSpec {
  name: string;
  label: string;
  type?: "text" | "password" | "number" | "textarea" | "select" | "checkbox";
  required?: boolean;
  placeholder?: string;
  hint?: string;
  options?: { label: string; value: string }[];
  nullable?: boolean;
  allowEmpty?: boolean;
  min?: number;
  max?: number;
  step?: number;
  defaultValue?: string | boolean;
}

function initialValues(
  fields: FieldSpec[],
  initial: Record<string, unknown>,
): Record<string, string | boolean> {
  const values: Record<string, string | boolean> = {};
  for (const field of fields) {
    const raw = initial[field.name];
    if (field.type === "checkbox") {
      values[field.name] = typeof raw === "boolean" ? raw : Boolean(field.defaultValue);
    } else if (raw === null || raw === undefined) {
      values[field.name] = field.defaultValue === undefined ? "" : String(field.defaultValue);
    } else {
      values[field.name] = String(raw);
    }
  }
  return values;
}

export function FormModal(props: {
  open: boolean;
  title: string;
  description?: string;
  fields: FieldSpec[];
  initial?: Record<string, unknown>;
  submitLabel?: string;
  submitIcon?: JSX.Element;
  danger?: boolean;
  onSubmit: (values: Record<string, unknown>) => Promise<void> | void;
  onClose: () => void;
}) {
  const [values, setValues] = createSignal<Record<string, string | boolean>>({});
  const [errors, setErrors] = createSignal<Record<string, string>>({});
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  createEffect(
    on(
      () => props.open,
      (open) => {
        if (open) {
          setValues(initialValues(props.fields, props.initial ?? {}));
          setErrors({});
          setError("");
          setBusy(false);
        }
      },
    ),
  );

  function setValue(name: string, value: string | boolean): void {
    setValues({ ...values(), [name]: value });
    if (errors()[name]) {
      const next = { ...errors() };
      delete next[name];
      setErrors(next);
    }
  }

  function buildPayload(): Record<string, unknown> | null {
    const nextErrors: Record<string, string> = {};
    const payload: Record<string, unknown> = {};
    for (const field of props.fields) {
      const raw = values()[field.name];
      if (field.type === "checkbox") {
        payload[field.name] = Boolean(raw);
        continue;
      }
      const text = typeof raw === "string" ? raw.trim() : "";
      if (text === "") {
        if (field.required) {
          nextErrors[field.name] = "Required";
        } else if (field.allowEmpty) {
          payload[field.name] = "";
        } else if (field.nullable) {
          payload[field.name] = null;
        }
        continue;
      }
      if (field.type === "number") {
        const numberValue = Number(text);
        if (!Number.isFinite(numberValue) || !Number.isInteger(numberValue)) {
          nextErrors[field.name] = "Enter a whole number";
          continue;
        }
        if (field.min !== undefined && numberValue < field.min) {
          nextErrors[field.name] = `Minimum is ${field.min}`;
          continue;
        }
        if (field.max !== undefined && numberValue > field.max) {
          nextErrors[field.name] = `Maximum is ${field.max}`;
          continue;
        }
        payload[field.name] = numberValue;
      } else {
        payload[field.name] = text;
      }
    }
    setErrors(nextErrors);
    if (Object.keys(nextErrors).length > 0) return null;
    return payload;
  }

  async function submit(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    const payload = buildPayload();
    if (!payload) return;
    setBusy(true);
    setError("");
    try {
      await props.onSubmit(payload);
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
      <form class="form" onSubmit={(event) => void submit(event)}>
        <Show when={props.description}>
          <p class="form-description">{props.description}</p>
        </Show>
        <div class="form-grid">
          <For each={props.fields}>
            {(field) => (
              <Show
                when={field.type !== "checkbox"}
                fallback={
                  <div class="form-span">
                    <Checkbox
                      label={field.label}
                      hint={field.hint}
                      checked={Boolean(values()[field.name])}
                      onChange={(checked) => setValue(field.name, checked)}
                    />
                  </div>
                }
              >
                <Field
                  label={field.label}
                  hint={field.hint}
                  required={field.required}
                  error={errors()[field.name]}
                >
                  <Show when={field.type === "select"} fallback={
                    <Show when={field.type === "textarea"} fallback={
                      <TextInput
                        type={field.type === "number" ? "number" : field.type === "password" ? "password" : "text"}
                        value={String(values()[field.name] ?? "")}
                        placeholder={field.placeholder}
                        min={field.min}
                        max={field.max}
                        step={field.step}
                        invalid={Boolean(errors()[field.name])}
                        onInput={(event) => setValue(field.name, event.currentTarget.value)}
                      />
                    }>
                      <Textarea
                        value={String(values()[field.name] ?? "")}
                        placeholder={field.placeholder}
                        rows={4}
                        invalid={Boolean(errors()[field.name])}
                        onInput={(event) => setValue(field.name, event.currentTarget.value)}
                      />
                    </Show>
                  }>
                    <Select
                      value={String(values()[field.name] ?? "")}
                      invalid={Boolean(errors()[field.name])}
                      onChange={(event) => setValue(field.name, event.currentTarget.value)}
                    >
                      <Show when={!field.required || field.nullable}>
                        <option value="">{field.nullable ? "— clear —" : "— choose —"}</option>
                      </Show>
                      <For each={field.options ?? []}>
                        {(option) => <option value={option.value}>{option.label}</option>}
                      </For>
                    </Select>
                  </Show>
                </Field>
              </Show>
            )}
          </For>
        </div>
        <Show when={error()}>
          <ErrorBanner message={error()} />
        </Show>
        <div class="modal-actions">
          <Button type="button" variant="secondary" onClick={props.onClose} disabled={busy()}>
            Cancel
          </Button>
          <Button
            type="submit"
            variant={props.danger ? "danger" : "primary"}
            loading={busy()}
            icon={props.submitIcon}
          >
            {props.submitLabel ?? "Save"}
          </Button>
        </div>
      </form>
    </Modal>
  );
}
