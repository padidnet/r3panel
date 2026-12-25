import type { JSX } from "solid-js";

type IconProps = { class?: string };

function StrokeIcon(props: IconProps & { children: JSX.Element; viewBox?: string }) {
  return (
    <svg
      class={props.class}
      viewBox={props.viewBox ?? "0 0 16 16"}
      fill="none"
      stroke="currentColor"
      stroke-width="1.6"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
      xmlns="http://www.w3.org/2000/svg"
    >
      {props.children}
    </svg>
  );
}

export function ExternalLinkIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M6 3h7v7" />
      <path d="M13 3 5 11" />
    </StrokeIcon>
  );
}

export function PlusIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M8 3v10M3 8h10" />
    </StrokeIcon>
  );
}

export function DashboardIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <rect x="2" y="2" width="5" height="5" rx="1" />
      <rect x="9" y="2" width="5" height="5" rx="1" />
      <rect x="2" y="9" width="5" height="5" rx="1" />
      <rect x="9" y="9" width="5" height="5" rx="1" />
    </StrokeIcon>
  );
}

export function UsersIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <circle cx="6" cy="5" r="2.5" />
      <path d="M1.5 13.5c0-2.2 2-3.5 4.5-3.5s4.5 1.3 4.5 3.5" />
      <path d="M10.5 3.4a2 2 0 0 1 0 3.8M11.4 9.8c1.9.4 3.1 1.6 3.1 3.7" />
    </StrokeIcon>
  );
}

export function PackageIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M8 1.8 13.5 4.6v6.8L8 14.2 2.5 11.4V4.6z" />
      <path d="M2.5 4.6 8 7.4l5.5-2.8M8 7.4v6.8" />
    </StrokeIcon>
  );
}

export function JobsIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M3 4h10M3 8h7M3 12h5" />
      <path d="m12 10 1.5 1.5L12 13" />
    </StrokeIcon>
  );
}

export function AuditIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M4 2h7l2 2v10H4z" />
      <path d="M6 6h5M6 9h5M6 12h3" />
    </StrokeIcon>
  );
}

export function MetricsIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M2.5 13.5h11" />
      <path d="M4 13V8M8 13V4M12 13V6" />
    </StrokeIcon>
  );
}

export function FilesIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M1.8 4.2h4.4l1.4 1.6h6.6v6.8H1.8z" />
    </StrokeIcon>
  );
}

export function DatabaseIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <ellipse cx="8" cy="4" rx="5" ry="2.2" />
      <path d="M3 4v4c0 1.2 2.2 2.2 5 2.2s5-1 5-2.2V4" />
      <path d="M3 8v4c0 1.2 2.2 2.2 5 2.2s5-1 5-2.2V8" />
    </StrokeIcon>
  );
}

export function GlobeIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <circle cx="8" cy="8" r="6" />
      <path d="M2 8h12" />
      <path d="M8 2c2 1.8 3 3.8 3 6s-1 4.2-3 6c-2-1.8-3-3.8-3-6s1-4.2 3-6z" />
    </StrokeIcon>
  );
}

export function ClockIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 4.5V8l2.5 1.5" />
    </StrokeIcon>
  );
}

export function ShieldIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M8 2 13 4v4c0 3-2.2 5.2-5 6-2.8-.8-5-3-5-6V4z" />
      <path d="m5.8 8 1.5 1.5 3.1-3.1" />
    </StrokeIcon>
  );
}

export function AccountIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <circle cx="8" cy="5" r="2.5" />
      <path d="M2.5 14c0-3 2.5-4.5 5.5-4.5s5.5 1.5 5.5 4.5" />
    </StrokeIcon>
  );
}

export function KeyIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <circle cx="5.5" cy="8" r="2.5" />
      <path d="M8 8h6M11 8v2M13 8v1.5" />
    </StrokeIcon>
  );
}

export function SlidersIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <path d="M3 4h10M3 8h10M3 12h10" />
      <circle cx="6" cy="4" r="1.2" fill="currentColor" />
      <circle cx="10" cy="8" r="1.2" fill="currentColor" />
      <circle cx="7" cy="12" r="1.2" fill="currentColor" />
    </StrokeIcon>
  );
}

export function TokenIcon(props: IconProps) {
  return (
    <StrokeIcon class={props.class}>
      <rect x="2" y="4" width="12" height="8" rx="2" />
      <circle cx="5.5" cy="8" r="1.2" fill="currentColor" />
      <path d="M8.5 8h3.5" />
    </StrokeIcon>
  );
}
