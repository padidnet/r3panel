import { Show, createMemo, createResource, createSignal, onCleanup, onMount } from "solid-js";
import { useLocation, useNavigate } from "@solidjs/router";
import { Card, ErrorBanner, PageHeader } from "../components/ui/Feedback";
import { PlusIcon } from "../components/ui/Icons";
import { ConfirmDialog } from "../components/ui/ConfirmDialog";
import { FormModal, type FieldSpec } from "../components/ui/FormModal";
import { toast } from "../components/ui/Toast";
import { FileTable } from "../components/files/FileTable";
import { FileToolbar } from "../components/files/FileToolbar";
import { FileViewer } from "../components/files/FileViewer";
import { UploadQueue } from "../components/files/UploadQueue";
import { useDufsUploads, type UploadEntry } from "../components/files/useDufsUploads";
import {
  createDufsFile,
  createDufsFolder,
  deleteDufsEntry,
  dufsHeadExists,
  dufsHref,
  fetchDufsIndex,
  filesDirUrl,
  filesEntryUrl,
  filesRootUrl,
  isDirectory,
  joinPath,
  moveDufsEntry,
  normalizePath,
  splitPath,
  type DufsPathItem,
} from "../lib/dufs";
import { api, apiErrorMessage } from "../lib/api";
import { currentUser } from "../lib/session";
import { useRole } from "../lib/role";
import "../styles/files.css";

interface MoveTarget {
  entryName: string;
  fullPath: string;
  directory: boolean;
  sourceUrl: string;
  fromViewer: boolean;
  returnMode?: "edit" | "view";
}

type NameDialog =
  | { kind: "new-folder" }
  | { kind: "new-file" }
  | { kind: "move"; target: MoveTarget }
  | { kind: "chmod"; entryName: string; fullPath: string };

interface ArchiveTarget {
  kind: "compress" | "extract";
  entryName: string;
  fullPath: string;
}

interface FileOperationResponse {
  id: string;
  status: string;
  message: string;
}

interface DeleteTarget {
  displayName: string;
  url: string;
  fromViewer: boolean;
}

interface OverwriteTarget {
  sourceUrl: string;
  destinationUrl: string;
  destinationPath: string;
  target: MoveTarget;
}

interface WebkitEntry {
  isFile: boolean;
  isDirectory: boolean;
  name: string;
  file?: (success: (file: File) => void, error?: (error: unknown) => void) => void;
  createReader?: () => {
    readEntries: (success: (entries: WebkitEntry[]) => void, error?: (error: unknown) => void) => void;
  };
}

async function readDropEntry(entry: WebkitEntry, parts: string[], output: UploadEntry[]): Promise<void> {
  if (entry.isFile && entry.file) {
    const file = await new Promise<File>((resolve, reject) => {
      entry.file?.(resolve, reject);
    });
    if (file.name) output.push({ file, parts });
    return;
  }
  if (entry.isDirectory && entry.createReader) {
    const reader = entry.createReader();
    const nextParts = [...parts, entry.name];
    for (;;) {
      const batch = await new Promise<WebkitEntry[]>((resolve, reject) => {
        reader.readEntries(resolve, reject);
      });
      if (batch.length === 0) break;
      for (const child of batch) {
        await readDropEntry(child, nextParts, output);
      }
    }
  }
}

async function collectDropEntries(dataTransfer: DataTransfer | null): Promise<UploadEntry[]> {
  if (!dataTransfer) return [];
  const items = Array.from(dataTransfer.items ?? []);
  const entries: WebkitEntry[] = [];
  for (const item of items) {
    const getter = (item as DataTransferItem & { webkitGetAsEntry?: () => WebkitEntry | null })
      .webkitGetAsEntry;
    const entry = getter?.call(item);
    if (entry) entries.push(entry);
  }
  if (entries.length > 0) {
    const output: UploadEntry[] = [];
    for (const entry of entries) {
      await readDropEntry(entry, [], output);
    }
    return output;
  }
  return Array.from(dataTransfer.files ?? [])
    .filter((file) => file.size > 0 || file.name.length > 0)
    .map((file) => ({ file, parts: [] }));
}

export function FilesPage() {
  const role = useRole();
  const location = useLocation();
  const navigate = useNavigate();
  const user = () => currentUser();
  const username = () => user()?.username ?? "";
  const params = createMemo(() => new URLSearchParams(location.search));
  const path = () => normalizePath(params().get("path") ?? "");
  const searchQuery = () => params().get("q") ?? "";
  const sort = () => params().get("sort") ?? undefined;
  const order = () => params().get("order") ?? undefined;
  const fileName = () => params().get("file") ?? "";
  const filesBase = () => role.href("/files");
  const filesHref = (params: Parameters<typeof dufsHref>[0]) => dufsHref(params, filesBase());
  const fileMode = (): "edit" | "view" => (params().get("mode") === "edit" ? "edit" : "view");

  const requestKey = createMemo(() => {
    const account = username();
    if (!account) return null;
    return JSON.stringify({
      username: account,
      path: path(),
      q: searchQuery(),
      sort: sort(),
      order: order(),
    });
  });

  const [index, { refetch }] = createResource(requestKey, async (key) => {
    const request = JSON.parse(key) as {
      username: string;
      path: string;
      q: string;
      sort?: string;
      order?: string;
    };
    return fetchDufsIndex(request.username, request.path, {
      q: request.q || undefined,
      sort: request.sort,
      order: request.order,
    });
  });

  const uploads = useDufsUploads(() => { void refetch(); });

  const [nameDialog, setNameDialog] = createSignal<NameDialog | null>(null);
  const [archiveTarget, setArchiveTarget] = createSignal<ArchiveTarget | null>(null);
  const [deleteTarget, setDeleteTarget] = createSignal<DeleteTarget | null>(null);
  const [overwriteTarget, setOverwriteTarget] = createSignal<OverwriteTarget | null>(null);
  const [dragging, setDragging] = createSignal(false);
  let dragDepth = 0;

  const canUpload = () => !fileName() && Boolean(index()?.allow_upload);

  function refresh(): void {
    void refetch();
  }

  function goToListing(pathValue: string, query = searchQuery()): void {
    navigate(
      filesHref({
        path: pathValue,
        q: query || undefined,
        sort: sort(),
        order: order(),
      }),
    );
  }

  function openMoveForEntry(entry: DufsPathItem): void {
    const account = username();
    const directory = isDirectory(entry);
    const dirUrl = filesDirUrl(account, path());
    const fullPath = joinPath(path(), entry.name);
    setNameDialog({
      kind: "move",
      target: {
        entryName: entry.name,
        fullPath,
        directory,
        sourceUrl: filesEntryUrl(dirUrl, entry.name, directory),
        fromViewer: false,
      },
    });
  }

  function openMoveForViewer(): void {
    const account = username();
    const active = fileName();
    const fullPath = joinPath(path(), active);
    setNameDialog({
      kind: "move",
      target: {
        entryName: active,
        fullPath,
        directory: false,
        sourceUrl: filesEntryUrl(filesDirUrl(account, path()), active, false),
        fromViewer: true,
        returnMode: fileMode(),
      },
    });
  }

  function openDeleteForEntry(entry: DufsPathItem): void {
    const directory = isDirectory(entry);
    setDeleteTarget({
      displayName: entry.name,
      url: filesEntryUrl(filesDirUrl(username(), path()), entry.name, directory),
      fromViewer: false,
    });
  }

  function openChmodForEntry(entry: DufsPathItem): void {
    setNameDialog({
      kind: "chmod",
      entryName: entry.name,
      fullPath: joinPath(path(), entry.name),
    });
  }

  function openArchiveForEntry(entry: DufsPathItem, kind: "compress" | "extract"): void {
    setArchiveTarget({
      kind,
      entryName: entry.name,
      fullPath: joinPath(path(), entry.name),
    });
  }

  async function runFileOperation(body: {
    kind: "chmod" | "compress" | "extract";
    path: string;
    mode?: string;
  }): Promise<FileOperationResponse> {
    const account = user();
    if (!account) throw new Error("No active account");
    return api.post<FileOperationResponse>(`/v1/users/${account.id}/files/operations`, body);
  }

  async function confirmArchive(): Promise<void> {
    const target = archiveTarget();
    if (!target) return;
    const result = await runFileOperation({ kind: target.kind, path: target.fullPath });
    setArchiveTarget(null);
    toast.success(result.message);
    refresh();
    if (result.status === "pending") {
      window.setTimeout(refresh, 1500);
    }
  }

  function openDeleteForViewer(): void {
    const active = fileName();
    setDeleteTarget({
      displayName: active,
      url: filesEntryUrl(filesDirUrl(username(), path()), active, false),
      fromViewer: true,
    });
  }

  function afterMove(target: MoveTarget, destinationPath: string): void {
    toast.success(`Moved ${target.entryName} to ${destinationPath}`);
    if (target.fromViewer) {
      const split = splitPath(destinationPath);
      navigate(filesHref({ path: split.dir, file: split.name, mode: target.returnMode ?? "view" }));
      return;
    }
    const split = splitPath(destinationPath);
    goToListing(split.dir, "");
    refresh();
  }

  async function submitNameDialog(values: Record<string, unknown>): Promise<void> {
    const dialog = nameDialog();
    if (!dialog) return;
    const raw = String(values.name ?? "").trim();
    if (!raw) throw new Error("Name is required");
    const account = username();
    if (dialog.kind === "new-folder") {
      const url = filesEntryUrl(filesDirUrl(account, path()), raw, true);
      await createDufsFolder(url);
      setNameDialog(null);
      toast.success(`Created folder ${raw}`);
      goToListing(joinPath(path(), raw), "");
      return;
    }
    if (dialog.kind === "new-file") {
      const url = filesEntryUrl(filesDirUrl(account, path()), raw, false);
      await createDufsFile(url);
      setNameDialog(null);
      toast.success(`Created file ${raw}`);
      const split = splitPath(joinPath(path(), raw));
      navigate(filesHref({ path: split.dir, file: split.name, mode: "edit" }));
      return;
    }
    if (dialog.kind === "chmod") {
      const result = await runFileOperation({
        kind: "chmod",
        path: dialog.fullPath,
        mode: raw,
      });
      setNameDialog(null);
      toast.success(result.message);
      refresh();
      if (result.status === "pending") {
        window.setTimeout(refresh, 1500);
      }
      return;
    }
    const target = dialog.target;
    const newPath = normalizePath(raw);
    if (!newPath) throw new Error("New path is required");
    if (newPath === target.fullPath) {
      setNameDialog(null);
      return;
    }
    const destinationUrl = filesEntryUrl(filesRootUrl(account), newPath, target.directory);
    const exists = await dufsHeadExists(destinationUrl);
    if (exists) {
      setNameDialog(null);
      setOverwriteTarget({
        sourceUrl: target.sourceUrl,
        destinationUrl,
        destinationPath: newPath,
        target,
      });
      return;
    }
    await moveDufsEntry(target.sourceUrl, destinationUrl);
    setNameDialog(null);
    afterMove(target, newPath);
  }

  async function confirmOverwrite(): Promise<void> {
    const pending = overwriteTarget();
    if (!pending) return;
    await moveDufsEntry(pending.sourceUrl, pending.destinationUrl);
    setOverwriteTarget(null);
    afterMove(pending.target, pending.destinationPath);
  }

  async function confirmDelete(): Promise<void> {
    const target = deleteTarget();
    if (!target) return;
    await deleteDufsEntry(target.url);
    setDeleteTarget(null);
    toast.success(`Deleted ${target.displayName}`);
    if (target.fromViewer) {
      navigate(filesHref({ path: path() }));
    } else {
      refresh();
    }
  }

  function requestUpload(files: File[]): void {
    if (!canUpload() || files.length === 0) return;
    uploads.enqueue(
      files.map((file) => ({ file, parts: [] })),
      filesDirUrl(username(), path()),
    );
  }

  function dragEnter(event: DragEvent): void {
    if (!canUpload()) return;
    event.preventDefault();
    dragDepth += 1;
    setDragging(true);
  }

  function dragOver(event: DragEvent): void {
    if (!canUpload()) return;
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
  }

  function dragLeave(event: DragEvent): void {
    if (!canUpload()) return;
    event.preventDefault();
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) setDragging(false);
  }

  function drop(event: DragEvent): void {
    if (!canUpload()) return;
    event.preventDefault();
    dragDepth = 0;
    setDragging(false);
    const directory = filesDirUrl(username(), path());
    void collectDropEntries(event.dataTransfer).then((entries) => {
      if (entries.length > 0) uploads.enqueue(entries, directory);
    });
  }

  function beforeUnload(event: BeforeUnloadEvent): void {
    if (!uploads.items().some((item) => item.status === "queued" || item.status === "uploading")) return;
    event.preventDefault();
    event.returnValue = "";
  }

  onMount(() => window.addEventListener("beforeunload", beforeUnload));
  onCleanup(() => window.removeEventListener("beforeunload", beforeUnload));

  const dialogTitle = () => {
    const dialog = nameDialog();
    if (!dialog) return "";
    if (dialog.kind === "new-folder") return "New folder";
    if (dialog.kind === "new-file") return "New file";
    if (dialog.kind === "chmod") return `Permissions for ${dialog.entryName}`;
    return `Move or rename ${dialog.target.entryName}`;
  };

  const dialogFields = (): FieldSpec[] => {
    const dialog = nameDialog();
    if (!dialog) return [];
    if (dialog.kind === "new-folder") {
      return [{ name: "name", label: "Folder name", required: true, placeholder: "folder" }];
    }
    if (dialog.kind === "new-file") {
      return [{ name: "name", label: "File name", required: true, placeholder: "notes.txt" }];
    }
    if (dialog.kind === "chmod") {
      return [
        {
          name: "name",
          label: "Mode (octal)",
          required: true,
          placeholder: "644",
          hint: "For example 644 for files or 755 for executable files/folders.",
        },
      ];
    }
    return [
      {
        name: "name",
        label: "New path",
        required: true,
        hint: "Relative to your home directory, for example public_html/notes.txt.",
      },
    ];
  };

  const dialogInitial = () => {
    const dialog = nameDialog();
    if (dialog?.kind === "move") return { name: dialog.target.fullPath };
    if (dialog?.kind === "chmod") return { name: "644" };
    return { name: "" };
  };

  const dialogSubmitLabel = () => {
    const dialog = nameDialog();
    if (!dialog) return "Save";
    if (dialog.kind === "new-folder") return "Create folder";
    if (dialog.kind === "new-file") return "Create file";
    if (dialog.kind === "chmod") return "Change permissions";
    return "Move";
  };

  return (
    <div
      class="stack files-page"
      classList={{ "files-dragging": dragging() }}
      onDragEnter={dragEnter}
      onDragOver={dragOver}
      onDragLeave={dragLeave}
      onDrop={drop}
    >
      <PageHeader
        title="Files"
        subtitle="Browse, upload, edit and download files in your hosting account."
      />

      <Show when={username()} fallback={<div class="loading">Loading account…</div>}>
        <Show
          when={fileName()}
          fallback={
            <>
              <Show when={index.error}>
                <ErrorBanner message={apiErrorMessage(index.error)} />
              </Show>
              <Card>
                <div class="files-browser">
                  <FileToolbar
                    username={username()}
                    base={filesBase()}
                    path={path()}
                    query={searchQuery()}
                    sort={sort()}
                    order={order()}
                    allowUpload={Boolean(index()?.allow_upload)}
                    allowArchive={Boolean(index()?.allow_archive)}
                    allowSearch={Boolean(index()?.allow_search)}
                    onSearch={(value) => goToListing(path(), value)}
                    onRefresh={refresh}
                    onNewFolder={() => setNameDialog({ kind: "new-folder" })}
                    onNewFile={() => setNameDialog({ kind: "new-file" })}
                    onUploadFiles={requestUpload}
                  />
                  <Show when={index.loading && !index()}>
                    <div class="loading">Loading folder…</div>
                  </Show>
                  <Show when={index()}>
                    {(data) => (
                      <FileTable
                        username={username()}
                        base={filesBase()}
                        path={path()}
                        query={searchQuery()}
                        sort={sort()}
                        order={order()}
                        index={data()}
                        onMove={openMoveForEntry}
                        onDelete={openDeleteForEntry}
                        onChmod={openChmodForEntry}
                        onCompress={(entry) => openArchiveForEntry(entry, "compress")}
                        onExtract={(entry) => openArchiveForEntry(entry, "extract")}
                      />
                    )}
                  </Show>
                </div>
              </Card>
              <UploadQueue
                items={uploads.items()}
                onRetry={(id) => void uploads.retry(id)}
                onDismiss={uploads.dismiss}
                onClearFinished={uploads.clearFinished}
              />
            </>
          }
        >
          <Card>
            <FileViewer
              username={username()}
              base={filesBase()}
              path={path()}
              fileName={fileName()}
              mode={fileMode()}
              canDelete={Boolean(index()?.allow_delete)}
              onMove={openMoveForViewer}
              onDelete={openDeleteForViewer}
            />
          </Card>
        </Show>
      </Show>

      <Show when={dragging()}>
        <div class="files-drop-overlay">
          <strong>Drop files to upload</strong>
          <span>Folders are traversed and files upload directly to this folder.</span>
        </div>
      </Show>

      <FormModal
        open={nameDialog() !== null}
        title={dialogTitle()}
        fields={dialogFields()}
        initial={dialogInitial()}
        submitLabel={dialogSubmitLabel()}
        submitIcon={
          nameDialog()?.kind === "new-folder" || nameDialog()?.kind === "new-file" ? (
            <PlusIcon class="btn-icon" />
          ) : undefined
        }
        onSubmit={submitNameDialog}
        onClose={() => setNameDialog(null)}
      />
      <ConfirmDialog
        open={overwriteTarget() !== null}
        title="Overwrite existing file?"
        message={`${overwriteTarget()?.destinationPath ?? ""} already exists. Replace it?`}
        confirmLabel="Overwrite"
        danger
        onConfirm={confirmOverwrite}
        onClose={() => setOverwriteTarget(null)}
      />
      <ConfirmDialog
        open={archiveTarget() !== null}
        title={archiveTarget()?.kind === "extract" ? "Extract archive" : "Compress entry"}
        message={
          archiveTarget()?.kind === "extract"
            ? `Extract \`${archiveTarget()?.entryName ?? ""}\` into a new folder next to the archive?`
            : `Create \`${archiveTarget()?.entryName ?? ""}.tar.gz\` in this folder?`
        }
        confirmLabel={archiveTarget()?.kind === "extract" ? "Extract" : "Compress"}
        onConfirm={confirmArchive}
        onClose={() => setArchiveTarget(null)}
      />
      <ConfirmDialog
        open={deleteTarget() !== null}
        title="Delete entry"
        message={`Delete \`${deleteTarget()?.displayName ?? ""}\`? This cannot be undone.`}
        confirmLabel="Delete"
        danger
        onConfirm={confirmDelete}
        onClose={() => setDeleteTarget(null)}
      />
    </div>
  );
}
