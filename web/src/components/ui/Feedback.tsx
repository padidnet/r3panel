import { For, Show, type JSX } from "solid-js";

export function ErrorBanner(props: { message: string }) {
  return (
    <div class="error-banner" role="alert">
      {props.message}
    </div>
  );
}

export function Hint(props: { children: JSX.Element }) {
  return <p class="hint">{props.children}</p>;
}

export function EmptyState(props: { title: string; children?: JSX.Element }) {
  return (
    <div class="empty-state">
      <strong>{props.title}</strong>
      <Show when={props.children}>
        <p>{props.children}</p>
      </Show>
    </div>
  );
}

export function Loading(props: { label?: string }) {
  return <div class="loading">{props.label ?? "Loading…"}</div>;
}

export function Badge(props: {
  tone?: "neutral" | "good" | "warn" | "danger" | "info";
  children: JSX.Element;
}) {
  return <span class={`badge badge-${props.tone ?? "neutral"}`}>{props.children}</span>;
}

export function KeyValue(props: { label: string; children: JSX.Element }) {
  return (
    <div class="key-value">
      <dt>{props.label}</dt>
      <dd>{props.children}</dd>
    </div>
  );
}

export function KeyValueGrid(props: { children: JSX.Element }) {
  return <dl class="key-value-grid">{props.children}</dl>;
}

export function StatCard(props: {
  label: string;
  value: string | number;
  hint?: string;
  tone?: "neutral" | "good" | "warn" | "danger" | "info";
}) {
  return (
    <div class={`stat-card${props.tone ? ` stat-${props.tone}` : ""}`}>
      <span class="stat-label">{props.label}</span>
      <strong class="stat-value">{props.value}</strong>
      <Show when={props.hint}>
        <span class="stat-hint">{props.hint}</span>
      </Show>
    </div>
  );
}

export function Card(props: {
  title?: string;
  subtitle?: string;
  actions?: JSX.Element;
  children: JSX.Element;
  class?: string;
}) {
  return (
    <section class={`card${props.class ? ` ${props.class}` : ""}`}>
      <Show when={props.title || props.actions}>
        <header class="card-header">
          <div>
            <Show when={props.title}>
              <h2>{props.title}</h2>
            </Show>
            <Show when={props.subtitle}>
              <p class="card-subtitle">{props.subtitle}</p>
            </Show>
          </div>
          <Show when={props.actions}>
            <div class="card-actions">{props.actions}</div>
          </Show>
        </header>
      </Show>
      <div class="card-body">{props.children}</div>
    </section>
  );
}

export function PageHeader(props: { title: string; subtitle?: string; actions?: JSX.Element }) {
  return (
    <header class="page-header">
      <div>
        <h1>{props.title}</h1>
        <Show when={props.subtitle}>
          <p class="page-subtitle">{props.subtitle}</p>
        </Show>
      </div>
      <Show when={props.actions}>
        <div class="page-actions">{props.actions}</div>
      </Show>
    </header>
  );
}

export function FormSection(props: {
  title: string;
  description?: string;
  icon?: JSX.Element;
  actions?: JSX.Element;
  children: JSX.Element;
  class?: string;
}) {
  return (
    <section class={`form-section${props.class ? ` ${props.class}` : ""}`}>
      <header class="form-section-header">
        <div class="form-section-heading">
          <Show when={props.icon}>
            <span class="form-section-icon">{props.icon}</span>
          </Show>
          <div>
            <h3>{props.title}</h3>
            <Show when={props.description}>
              <p>{props.description}</p>
            </Show>
          </div>
        </div>
        <Show when={props.actions}>
          <div class="form-section-actions">{props.actions}</div>
        </Show>
      </header>
      <div class="form-section-body">{props.children}</div>
    </section>
  );
}

export function TabBar<T extends string>(props: {
  tabs: { id: T; label: string; icon?: JSX.Element }[];
  active: T;
  onSelect: (id: T) => void;
}) {
  return (
    <div class="tab-bar" role="tablist">
      <For each={props.tabs}>
        {(tab) => (
          <button
            type="button"
            role="tab"
            aria-selected={props.active === tab.id}
            class={`tab${props.active === tab.id ? " tab-active" : ""}`}
            onClick={() => props.onSelect(tab.id)}
          >
            {tab.icon}
            {tab.label}
          </button>
        )}
      </For>
    </div>
  );
}
