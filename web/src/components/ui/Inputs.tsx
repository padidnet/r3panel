import { Show, splitProps, type ComponentProps, type JSX } from "solid-js";

export function Field(props: {
  label: string;
  hint?: string;
  error?: string;
  required?: boolean;
  children: JSX.Element;
}) {
  return (
    <label class="field">
      <span class="field-label">
        {props.label}
        <Show when={props.required}>
          <span class="required-mark" aria-hidden="true"> *</span>
        </Show>
      </span>
      {props.children}
      <Show when={props.hint}>
        <span class="field-hint">{props.hint}</span>
      </Show>
      <Show when={props.error}>
        <span class="field-error" role="alert">{props.error}</span>
      </Show>
    </label>
  );
}

type TextInputProps = ComponentProps<"input"> & { invalid?: boolean };

export function TextInput(props: TextInputProps) {
  const [local, rest] = splitProps(props, ["class", "invalid"]);
  return (
    <input
      {...rest}
      class={["input", local.invalid ? "input-invalid" : "", local.class ?? ""]
        .filter(Boolean)
        .join(" ")}
    />
  );
}

type SelectProps = ComponentProps<"select"> & { invalid?: boolean };

export function Select(props: SelectProps) {
  const [local, rest] = splitProps(props, ["class", "invalid", "children"]);
  return (
    <select
      {...rest}
      class={["input", "select", local.invalid ? "input-invalid" : "", local.class ?? ""]
        .filter(Boolean)
        .join(" ")}
    >
      {local.children}
    </select>
  );
}

type TextareaProps = ComponentProps<"textarea"> & { invalid?: boolean };

export function Textarea(props: TextareaProps) {
  const [local, rest] = splitProps(props, ["class", "invalid"]);
  return (
    <textarea
      {...rest}
      class={["input", "textarea", local.invalid ? "input-invalid" : "", local.class ?? ""]
        .filter(Boolean)
        .join(" ")}
    />
  );
}

export function Checkbox(props: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  hint?: string;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label class="checkbox">
      <input
        type="checkbox"
        checked={props.checked}
        disabled={props.disabled}
        onChange={(event) => props.onChange(event.currentTarget.checked)}
      />
      <span>
        {props.label}
        <Show when={props.hint}>
          <span class="field-hint checkbox-hint">{props.hint}</span>
        </Show>
      </span>
    </label>
  );
}
