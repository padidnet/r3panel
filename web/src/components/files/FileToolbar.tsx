import { A } from "@solidjs/router";
import { createEffect, createSignal, For, Show } from "solid-js";
import { dufsHref, filesDirUrl } from "../../lib/dufs";
import {
  DownloadIcon,
  HomeIcon,
  NewFileIcon,
  NewFolderIcon,
  RefreshIcon,
  SearchIcon,
  UploadIcon,
} from "./icons";

export function FileToolbar(props: {
  username: string;
  base: string;
  path: string;
  query: string;
  allowUpload: boolean;
  allowArchive: boolean;
  allowSearch: boolean;
  sort?: string;
  order?: string;
  onSearch: (query: string) => void;
  onRefresh: () => void;
  onNewFolder: () => void;
  onNewFile: () => void;
  onUploadFiles: (files: File[]) => void;
}) {
  const [search, setSearch] = createSignal(props.query);
  createEffect(() => setSearch(props.query));

  const parts = () => {
    if (!props.path) return [];
    const segments = props.path.split("/");
    return segments.map((name, index) => ({
      name,
      path: segments.slice(0, index + 1).join("/"),
    }));
  };

  return (
    <div class="files-toolbar">
      <div class="files-toolbar-row">
        <nav class="files-breadcrumb" aria-label="Current folder">
          <A href={dufsHref({ sort: props.sort, order: props.order }, props.base)} title="Root">
            <HomeIcon class="files-breadcrumb-home" />
          </A>
          <For each={parts()}>
            {(part, index) => (
              <>
                <span class="files-separator">/</span>
                <Show
                  when={index() < parts().length - 1}
                  fallback={<b>{part.name}</b>}
                >
                  <A href={dufsHref({ path: part.path, sort: props.sort, order: props.order }, props.base)}>
                    {part.name}
                  </A>
                </Show>
              </>
            )}
          </For>
        </nav>

        <div class="files-tools">
          <Show when={props.allowArchive}>
            <a
              class="file-tool"
              href={`${filesDirUrl(props.username, props.path)}?zip`}
              download=""
              title="Download folder as a .zip file"
              aria-label="Download folder as a .zip file"
            >
              <DownloadIcon />
            </a>
          </Show>
          <Show when={props.allowUpload}>
            <label class="file-tool" title="Upload files" aria-label="Upload files">
              <UploadIcon />
              <input
                type="file"
                multiple
                class="file-input-hidden"
                onChange={(event) => {
                  const files = Array.from(event.currentTarget.files ?? []);
                  event.currentTarget.value = "";
                  if (files.length) props.onUploadFiles(files);
                }}
              />
            </label>
            <button
              type="button"
              class="file-tool"
              title="New folder"
              aria-label="New folder"
              onClick={props.onNewFolder}
            >
              <NewFolderIcon />
            </button>
            <button
              type="button"
              class="file-tool"
              title="New file"
              aria-label="New file"
              onClick={props.onNewFile}
            >
              <NewFileIcon />
            </button>
          </Show>
          <button
            type="button"
            class="file-tool"
            title="Refresh"
            aria-label="Refresh"
            onClick={props.onRefresh}
          >
            <RefreshIcon />
          </button>
        </div>
      </div>

      <Show when={props.allowSearch}>
        <form
          class="files-searchbar"
          onSubmit={(event) => {
            event.preventDefault();
            props.onSearch(search().trim());
          }}
        >
          <SearchIcon class="files-search-icon" />
          <input
            type="search"
            name="q"
            maxlength="128"
            value={search()}
            placeholder="Search files and folders"
            aria-label="Search files and folders"
            onInput={(event) => setSearch(event.currentTarget.value)}
          />
        </form>
      </Show>
    </div>
  );
}
