export function Logo(props: { class?: string }) {
  return (
    <svg
      class={props.class}
      viewBox="0 0 502.4 502.4"
      aria-hidden="true"
      xmlns="http://www.w3.org/2000/svg"
    >
      <polygon
        fill="#707F7D"
        points="125.6,467.2 0,251.2 125.6,35.2 376.8,35.2 502.4,251.2 376.8,467.2"
      />
      <polygon
        fill="#617270"
        points="125.6,467.2 0,251.2 219.2,180.8 376.8,35.2 502.4,251.2 350.4,427.2"
      />
    </svg>
  );
}
