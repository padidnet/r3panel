import { For, Show, type JSX } from "solid-js";
import { EmptyState } from "./Feedback";

export interface Column<T> {
  header: string;
  render: (row: T) => JSX.Element;
  class?: string;
}

export function DataTable<T>(props: {
  columns: Column<T>[];
  rows: T[];
  empty?: string;
  rowKey?: (row: T) => string | number;
}) {
  return (
    <Show
      when={props.rows.length > 0}
      fallback={<EmptyState title={props.empty ?? "Nothing here yet."} />}
    >
      <div class="table-container">
        <div class="table-wrap">
          <table class="data-table">
            <thead>
              <tr>
                <For each={props.columns}>
                  {(column) => (
                    <th scope="col" class={column.class}>
                      {column.header}
                    </th>
                  )}
                </For>
              </tr>
            </thead>
            <tbody>
              <For each={props.rows}>
                {(row) => (
                  <tr>
                    <For each={props.columns}>
                      {(column) => (
                        <td class={column.class} data-label={column.header}>
                          {column.render(row)}
                        </td>
                      )}
                    </For>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    </Show>
  );
}
