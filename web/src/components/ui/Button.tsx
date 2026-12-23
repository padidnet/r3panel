import { splitProps, type ComponentProps, type JSX } from "solid-js";

export interface ButtonProps extends ComponentProps<"button"> {
  variant?: "primary" | "secondary" | "danger" | "ghost";
  size?: "sm" | "md";
  loading?: boolean;
  children?: JSX.Element;
}

export function Button(props: ButtonProps) {
  const [local, rest] = splitProps(props, [
    "variant",
    "size",
    "loading",
    "class",
    "disabled",
    "children",
  ]);
  const classes = () =>
    [
      "btn",
      `btn-${local.variant ?? "secondary"}`,
      local.size === "sm" ? "btn-sm" : "",
      local.class ?? "",
    ]
      .filter(Boolean)
      .join(" ");
  return (
    <button {...rest} class={classes()} disabled={local.disabled || local.loading}>
      <span class={local.loading ? "btn-loading" : undefined}>{local.children}</span>
    </button>
  );
}
