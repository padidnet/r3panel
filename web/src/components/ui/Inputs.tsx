import { For, Show, splitProps, type ComponentProps, type JSX } from "solid-js";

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

export function Toggle(props: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label: string;
  size?: "sm" | "md";
  busy?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={props.checked}
      aria-label={props.label}
      aria-busy={props.busy ? "true" : undefined}
      class={[
        "toggle",
        props.checked ? "toggle-on" : "toggle-off",
        props.size === "sm" ? "toggle-sm" : "",
        props.busy ? "toggle-busy" : "",
      ]
        .filter(Boolean)
        .join(" ")}
      disabled={props.disabled || props.busy}
      onClick={() => props.onChange(!props.checked)}
    >
      <span class="toggle-thumb" aria-hidden="true" />
    </button>
  );
}

export function ToggleRow(props: {
  label: string;
  description?: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  busy?: boolean;
  meta?: JSX.Element;
  onReset?: () => void;
  resetLabel?: string;
  children?: JSX.Element;
  class?: string;
}) {
  return (
    <div
      class={[
        "toggle-row",
        props.checked ? "toggle-row-on" : "toggle-row-off",
        props.disabled ? "toggle-row-disabled" : "",
        props.class ?? "",
      ]
        .filter(Boolean)
        .join(" ")}
    >
      <div class="toggle-row-copy">
        <span class="toggle-row-title">
          <span class="toggle-row-label">{props.label}</span>
          <Show when={props.meta}>{props.meta}</Show>
        </span>
        <Show when={props.description}>
          <span class="toggle-row-description">{props.description}</span>
        </Show>
        <Show when={props.children}>{props.children}</Show>
      </div>
      <div class="toggle-row-control">
        <Show when={props.onReset}>
          <button
            type="button"
            class="toggle-reset"
            disabled={props.disabled}
            onClick={() => props.onReset?.()}
          >
            {props.resetLabel ?? "Reset"}
          </button>
        </Show>
        <span
          class={`toggle-state ${props.checked ? "toggle-state-on" : "toggle-state-off"}`}
          aria-hidden="true"
        >
          {props.checked ? "Enabled" : "Disabled"}
        </span>
        <Toggle
          checked={props.checked}
          onChange={props.onChange}
          disabled={props.disabled}
          busy={props.busy}
          label={props.label}
        />
      </div>
    </div>
  );
}

export function SegmentedControl<T extends string>(props: {
  value: T;
  options: { label: string; value: T; hint?: string }[];
  onChange: (value: T) => void;
  ariaLabel: string;
  disabled?: boolean;
  size?: "sm" | "md";
}) {
  return (
    <div
      class={`segmented${props.size === "sm" ? " segmented-sm" : ""}`}
      role="radiogroup"
      aria-label={props.ariaLabel}
    >
      <For each={props.options}>
        {(option) => (
          <button
            type="button"
            role="radio"
            aria-checked={props.value === option.value}
            title={option.hint}
            class={`segmented-option${props.value === option.value ? " segmented-option-active" : ""}`}
            disabled={props.disabled}
            onClick={() => props.onChange(option.value)}
          >
            {option.label}
          </button>
        )}
      </For>
    </div>
  );
}
