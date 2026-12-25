import { For, Show } from "solid-js";
import { Button } from "../ui/Button";
import { Card } from "../ui/Feedback";
import { formatDufsFileSize, formatDufsUploadSize } from "../../lib/dufs";
import {
  uploadDisplayEta,
  uploadDisplaySpeed,
  type UploadItem,
} from "./useDufsUploads";

export function UploadQueue(props: {
  items: UploadItem[];
  onRetry: (id: number) => void;
  onDismiss: (id: number) => void;
  onClearFinished: () => void;
}) {
  const hasFinished = () => props.items.some((item) => item.status === "done");
  return (
    <Show when={props.items.length > 0}>
      <Card
        title="Uploads"
        subtitle="Files are sent directly to Dufs; failed uploads can resume from the uploaded byte offset."
        actions={
          <Show when={hasFinished()}>
            <Button type="button" size="sm" variant="secondary" onClick={props.onClearFinished}>
              Clear finished
            </Button>
          </Show>
        }
      >
        <div class="table-container">
          <div class="table-wrap">
            <table class="data-table files-table uploads-table">
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col">Status</th>
                  <th scope="col">Size</th>
                  <th scope="col">Progress</th>
                  <th scope="col">Speed</th>
                  <th scope="col">ETA</th>
                  <th scope="col">Actions</th>
                </tr>
              </thead>
              <tbody>
                <For each={props.items}>
                  {(item) => (
                    <tr>
                      <td data-label="Name"><code class="mono">{item.name}</code></td>
                      <td data-label="Status">
                        <span class={`upload-status upload-status-${item.status}`} title={item.error || undefined}>
                          {item.status === "done" && "✓"}
                          {item.status === "failed" && "✗"}
                          {item.status === "queued" && "Waiting"}
                          {item.status === "uploading" && "↑"}
                        </span>
                      </td>
                      <td data-label="Size">
                        {item.status === "uploading" || item.status === "failed"
                          ? formatDufsUploadSize(item.uploaded, item.total)
                          : formatDufsFileSize(item.total).join(" ")}
                      </td>
                      <td data-label="Progress">{Math.round(item.percent)}%</td>
                      <td data-label="Speed">{uploadDisplaySpeed(item)}</td>
                      <td data-label="ETA">{uploadDisplayEta(item)}</td>
                      <td data-label="Actions">
                        <span class="row-actions">
                          <Show when={item.status === "failed"}>
                            <Button
                              type="button"
                              size="sm"
                              variant="secondary"
                              onClick={() => props.onRetry(item.id)}
                              title={item.error || "Retry upload"}
                            >
                              Retry
                            </Button>
                          </Show>
                          <Show when={item.status === "done" || item.status === "failed"}>
                            <Button
                              type="button"
                              size="sm"
                              variant="secondary"
                              onClick={() => props.onDismiss(item.id)}
                            >
                              Dismiss
                            </Button>
                          </Show>
                        </span>
                      </td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </div>
      </Card>
    </Show>
  );
}
