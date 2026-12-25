import { A } from "@solidjs/router";
import { Show, createEffect, createResource, createSignal, onCleanup, onMount } from "solid-js";
import { Button } from "../ui/Button";
import { ErrorBanner } from "../ui/Feedback";
import { toast } from "../ui/Toast";
import {
  DUFS_EDITABLE_MAX_BYTES,
  dufsHref,
  encodingFromContentType,
  filesDirUrl,
  filesEntryUrl,
  isAudioFile,
  isImageFile,
  isPdfFile,
  isVideoFile,
  likelyTextBytes,
  saveDufsFile,
} from "../../lib/dufs";
import { DeleteIcon, DownloadIcon, MoveIcon, SaveIcon } from "./icons";

type LoadedFile =
  | { kind: "text"; text: string }
  | { kind: "binary" }
  | { kind: "too-large" };

export function FileViewer(props: {
  username: string;
  base: string;
  path: string;
  fileName: string;
  mode: "edit" | "view";
  canDelete: boolean;
  onMove: () => void;
  onDelete: () => void;
}) {
  const dirUrl = () => filesDirUrl(props.username, props.path);
  const fileUrl = () => filesEntryUrl(dirUrl(), props.fileName, false);
  const isMedia = () =>
    isImageFile(props.fileName) ||
    isVideoFile(props.fileName) ||
    isAudioFile(props.fileName) ||
    isPdfFile(props.fileName);
  const shouldLoadText = () => props.mode === "edit" || !isMedia();

  const [loaded, { refetch }] = createResource(
    () => (shouldLoadText() ? `${props.mode}:${fileUrl()}` : null),
    async (): Promise<LoadedFile> => {
      const response = await fetch(fileUrl(), {
        credentials: "same-origin",
        cache: "no-store",
      });
      if (!response.ok) {
        const message = (await response.text()).trim() || `${response.status} ${response.statusText}`;
        throw new Error(message);
      }
      const bytes = new Uint8Array(await response.arrayBuffer());
      if (bytes.length > DUFS_EDITABLE_MAX_BYTES) return { kind: "too-large" };
      if (!likelyTextBytes(bytes)) return { kind: "binary" };
      const encoding = encodingFromContentType(response.headers.get("content-type"));
      try {
        const text = new TextDecoder(encoding).decode(bytes);
        return { kind: "text", text };
      } catch {
        return { kind: "binary" };
      }
    },
  );

  const [draft, setDraft] = createSignal("");
  const [saved, setSaved] = createSignal("");
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal("");

  createEffect(() => {
    const value = loaded();
    if (value?.kind === "text") {
      setDraft(value.text);
      setSaved(value.text);
    }
  });

  const dirty = () => props.mode === "edit" && draft() !== saved();

  function beforeUnload(event: BeforeUnloadEvent): void {
    if (!dirty()) return;
    event.preventDefault();
    event.returnValue = "";
  }

  onMount(() => window.addEventListener("beforeunload", beforeUnload));
  onCleanup(() => window.removeEventListener("beforeunload", beforeUnload));

  async function save(): Promise<void> {
    if (!dirty() || saving()) return;
    setSaving(true);
    setError("");
    try {
      await saveDufsFile(fileUrl(), draft());
      setSaved(draft());
      toast.success(`Saved ${props.fileName}`);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Failed to save file");
    } finally {
      setSaving(false);
    }
  }

  function onEditorKeyDown(event: KeyboardEvent & { currentTarget: HTMLTextAreaElement }): void {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
      event.preventDefault();
      void save();
    }
  }

  return (
    <div class="stack">
      <div class="file-viewer-head">
        <div class="file-viewer-title">
          <A class="btn btn-secondary btn-sm" href={dufsHref({ path: props.path }, props.base)}>
            ← Back to folder
          </A>
          <div class="file-viewer-name">
            <span class="file-viewer-folder">{props.path ? `${props.path}/` : "/"}</span>
            <strong>{props.fileName}</strong>
            <span class="badge badge-neutral">{props.mode === "edit" ? "edit" : "view"}</span>
          </div>
        </div>
        <div class="row-actions">
          <a class="btn btn-secondary btn-sm" href={fileUrl()} download={props.fileName}>
            <DownloadIcon class="btn-icon" /> Download
          </a>
          <Show when={props.mode === "edit" && props.canDelete}>
            <Button type="button" size="sm" variant="secondary" onClick={props.onMove}>
              <MoveIcon class="btn-icon" /> Move
            </Button>
            <Button type="button" size="sm" variant="danger" onClick={props.onDelete}>
              <DeleteIcon class="btn-icon" /> Delete
            </Button>
          </Show>
          <Show when={props.mode === "edit"}>
            <Button
              type="button"
              size="sm"
              variant="primary"
              disabled={!dirty() || loaded()?.kind !== "text"}
              loading={saving()}
              onClick={() => void save()}
            >
              <SaveIcon class="btn-icon" /> Save
            </Button>
          </Show>
        </div>
      </div>

      <Show when={props.mode === "edit" && loaded.error}>
        <ErrorBanner message={loaded.error instanceof Error ? loaded.error.message : "Failed to open file"} />
      </Show>
      <Show when={props.mode === "view" && loaded.error}>
        <ErrorBanner message={loaded.error instanceof Error ? loaded.error.message : "Failed to open file"} />
      </Show>
      <Show when={error()}>
        <ErrorBanner message={error()} />
      </Show>

      <Show when={props.mode === "view" && isImageFile(props.fileName)}>
        <div class="file-preview-image-wrap">
          <img class="file-preview-image" src={fileUrl()} alt={props.fileName} />
        </div>
      </Show>

      <Show when={props.mode === "view" && isVideoFile(props.fileName)}>
        <video class="file-preview-media" controls playsinline preload="metadata" src={fileUrl()} />
      </Show>

      <Show when={props.mode === "view" && isAudioFile(props.fileName)}>
        <audio class="file-preview-audio" controls preload="metadata" src={fileUrl()} />
      </Show>

      <Show when={props.mode === "view" && isPdfFile(props.fileName)}>
        <iframe
          class="file-preview-frame"
          src={fileUrl()}
          title={props.fileName}
          sandbox=""
        />
      </Show>

      <Show when={shouldLoadText()}>
        <Show when={loaded.loading && !loaded()}>
          <div class="loading">Loading file…</div>
        </Show>
        <Show when={loaded()?.kind === "text"}>
          <textarea
            class="file-editor"
            classList={{ "file-editor-readonly": props.mode !== "edit" }}
            aria-label={props.mode === "edit" ? "Edit file" : "View file"}
            readOnly={props.mode !== "edit"}
            spellcheck={false}
            value={props.mode === "edit" ? draft() : loaded()?.kind === "text" ? (loaded() as { text: string }).text : ""}
            onInput={(event) => setDraft(event.currentTarget.value)}
            onKeyDown={(event) => {
              if (props.mode === "edit") onEditorKeyDown(event);
            }}
          />
        </Show>
        <Show when={loaded()?.kind === "binary" || loaded()?.kind === "too-large"}>
          <p class="files-message">
            {props.mode === "edit"
              ? "Cannot edit because file is too large or binary."
              : loaded()?.kind === "too-large"
                ? "File is too large to preview. Use Download to open it."
                : "No preview available for this file type. Use Download to open it."}
          </p>
          <Show when={props.mode === "edit" && loaded()?.kind === "too-large"}>
            <Button type="button" variant="secondary" size="sm" onClick={() => void refetch()}>
              Retry loading
            </Button>
          </Show>
        </Show>
      </Show>

      <Show when={props.mode === "view" && !shouldLoadText()}>
        <p class="hint">Previewing readonly file. Use Download to save a local copy.</p>
      </Show>
    </div>
  );
}
