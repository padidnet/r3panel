import { A } from "@solidjs/router";
import { For, Show } from "solid-js";
import {
  dufsHref,
  filesDirUrl,
  filesEntryUrl,
  formatDufsDirSize,
  formatDufsFileSize,
  formatDufsMtime,
  isDirectory,
  joinPath,
  splitPath,
  type DufsIndex,
  type DufsPathItem,
} from "../../lib/dufs";
import { EmptyState } from "../ui/Feedback";
import {
  CompressIcon,
  DeleteIcon,
  DownloadIcon,
  EditIcon,
  ExtractIcon,
  FileKindIcon,
  MoveIcon,
  PermissionsIcon,
  ViewIcon,
} from "./icons";

function targetFor(path: string, entry: DufsPathItem, base: string): string {
  const full = joinPath(path, entry.name);
  if (isDirectory(entry)) return dufsHref({ path: full }, base);
  const split = splitPath(full);
  return dufsHref({ path: split.dir, file: split.name, mode: "view" }, base);
}

function fileActionHref(path: string, entry: DufsPathItem, mode: "edit" | "view", base: string): string {
  const full = joinPath(path, entry.name);
  const split = splitPath(full);
  return dufsHref({ path: split.dir, file: split.name, mode }, base);
}

export function FileTable(props: {
  username: string;
  base: string;
  path: string;
  query: string;
  sort?: string;
  order?: string;
  index: DufsIndex;
  onMove: (entry: DufsPathItem) => void;
  onDelete: (entry: DufsPathItem) => void;
  onChmod: (entry: DufsPathItem) => void;
  onCompress: (entry: DufsPathItem) => void;
  onExtract: (entry: DufsPathItem) => void;
}) {
  const rows = () => props.index.paths ?? [];
  const dirUrl = () => filesDirUrl(props.username, props.path);
  function isArchive(name: string): boolean {
    const lower = name.toLowerCase();
    return lower.endsWith(".tar.gz") || lower.endsWith(".tgz") || lower.endsWith(".zip");
  }

  function sortHref(column: string): string {
    const order = props.sort === column ? (props.order === "desc" ? "asc" : "desc") : "desc";
    return dufsHref(
      {
        path: props.path,
        q: props.query,
        sort: column,
        order,
      },
      props.base,
    );
  }

  function sortArrow(column: string): string {
    if (props.sort !== column) return "";
    return props.order === "desc" ? " ↓" : " ↑";
  }

  function emptyTitle(): string {
    if (props.query) return "No results";
    if (props.index.dir_exists) return "Empty folder";
    return "Folder will be created when a file is uploaded";
  }

  return (
    <Show
      when={rows().length > 0}
      fallback={<EmptyState title={emptyTitle()} />}
    >
      <div class="table-container">
        <div class="table-wrap">
          <table class="data-table files-table">
            <thead>
              <tr>
                <th scope="col">
                  <A class="files-sort-link" href={sortHref("name")}>
                    Name{sortArrow("name")}
                  </A>
                </th>
                <th scope="col">
                  <A class="files-sort-link" href={sortHref("mtime")}>
                    Last Modified{sortArrow("mtime")}
                  </A>
                </th>
                <th scope="col" class="files-size-head">
                  <A class="files-sort-link" href={sortHref("size")}>
                    Size{sortArrow("size")}
                  </A>
                </th>
                <th scope="col">Actions</th>
              </tr>
            </thead>
            <tbody>
              <For each={rows()}>
                {(entry) => {
                  const directory = isDirectory(entry);
                  const url = filesEntryUrl(dirUrl(), entry.name, directory);
                  const canMove = () => props.index.allow_delete && props.index.allow_upload;
                  const canEdit = () => canMove() && !directory;
                  const canView = () => !canEdit() && !directory;
                  return (
                    <tr>
                      <td data-label="Name">
                        <span class="file-name-cell">
                          <FileKindIcon type={entry.path_type} class="file-kind-icon" />
                          <A
                            class="file-link"
                            href={targetFor(props.path, entry, props.base)}
                          >
                            {entry.name}
                          </A>
                        </span>
                      </td>
                      <td data-label="Last Modified" class="file-mtime-cell">
                        {formatDufsMtime(entry.mtime)}
                      </td>
                      <td data-label="Size" class="file-size-cell">
                        {directory
                          ? formatDufsDirSize(entry.size)
                          : formatDufsFileSize(entry.size).join(" ")}
                      </td>
                      <td data-label="Actions">
                        <span class="row-actions file-actions">
                          <Show when={!directory || props.index.allow_archive}>
                            <a
                              class="file-action"
                              href={directory ? `${url}?zip` : url}
                              download=""
                              title={directory ? "Download folder as a .zip file" : "Download file"}
                              aria-label={directory ? "Download folder as a .zip file" : "Download file"}
                            >
                              <DownloadIcon />
                            </a>
                          </Show>
                          <Show when={canView()}>
                            <A
                              class="file-action"
                              href={fileActionHref(props.path, entry, "view", props.base)}
                              title="View file"
                              aria-label="View file"
                            >
                              <ViewIcon />
                            </A>
                          </Show>
                          <Show when={canMove()}>
                            <button
                              type="button"
                              class="file-action"
                              title="Move & Rename"
                              aria-label="Move & Rename"
                              onClick={() => props.onMove(entry)}
                            >
                              <MoveIcon />
                            </button>
                          </Show>
                          <Show when={canMove()}>
                            <button
                              type="button"
                              class="file-action"
                              title="Change permissions"
                              aria-label="Change permissions"
                              onClick={() => props.onChmod(entry)}
                            >
                              <PermissionsIcon />
                            </button>
                            <button
                              type="button"
                              class="file-action"
                              title="Compress to .tar.gz"
                              aria-label="Compress to .tar.gz"
                              onClick={() => props.onCompress(entry)}
                            >
                              <CompressIcon />
                            </button>
                            <Show when={!directory && isArchive(entry.name)}>
                              <button
                                type="button"
                                class="file-action"
                                title="Extract archive"
                                aria-label="Extract archive"
                                onClick={() => props.onExtract(entry)}
                              >
                                <ExtractIcon />
                              </button>
                            </Show>
                          </Show>
                          <Show when={indexCanDelete(props.index)}>
                            <button
                              type="button"
                              class="file-action file-action-danger"
                              title="Delete"
                              aria-label="Delete"
                              onClick={() => props.onDelete(entry)}
                            >
                              <DeleteIcon />
                            </button>
                          </Show>
                          <Show when={canEdit()}>
                            <A
                              class="file-action"
                              href={fileActionHref(props.path, entry, "edit", props.base)}
                              title="Edit file"
                              aria-label="Edit file"
                            >
                              <EditIcon />
                            </A>
                          </Show>
                        </span>
                      </td>
                    </tr>
                  );
                }}
              </For>
            </tbody>
          </table>
        </div>
      </div>
    </Show>
  );
}

function indexCanDelete(index: DufsIndex): boolean {
  return index.allow_delete;
}
