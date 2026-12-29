import { withBase } from "./base";

export class ApiError extends Error {
  readonly status: number;
  readonly code: string | null;

  constructor(status: number, message: string, code: string | null = null) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
  }
}

type ErrorBody = { error?: unknown; code?: unknown };

let csrfToken = "";
let activeAccount = "";
let unauthorizedHandler: (() => void) | null = null;

export function setCsrfToken(value: string): void {
  csrfToken = value;
}

export function setActiveAccount(username: string): void {
  activeAccount = username.trim().toLowerCase();
}

export function onUnauthorized(handler: () => void): void {
  unauthorizedHandler = handler;
}

export interface RequestOptions {
  idempotencyKey?: string;
  signal?: AbortSignal;
}

async function request<T>(
  method: string,
  path: string,
  body?: unknown,
  options: RequestOptions = {},
): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
  }
  if (method !== "GET" && method !== "HEAD" && csrfToken) {
    headers["X-CSRF-Token"] = csrfToken;
  }
  if (options.idempotencyKey) {
    headers["Idempotency-Key"] = options.idempotencyKey;
  }
  if (activeAccount) {
    headers["X-R3Panel-Account"] = activeAccount;
  }

  let response: Response;
  try {
    response = await fetch(withBase(path), {
      method,
      credentials: "same-origin",
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: options.signal,
    });
  } catch (error) {
    if (error instanceof DOMException && error.name === "AbortError") {
      throw error;
    }
    throw new ApiError(0, "Network request failed");
  }

  const text = await response.text();
  let data: unknown = undefined;
  if (text.length > 0) {
    try {
      data = JSON.parse(text);
    } catch {
      data = text;
    }
  }

  if (!response.ok) {
    const parsed = typeof data === "object" && data !== null ? (data as ErrorBody) : {};
    const message =
      typeof parsed.error === "string" && parsed.error.length > 0
        ? parsed.error
        : response.statusText || `Request failed (${response.status})`;
    const code = typeof parsed.code === "string" ? parsed.code : null;
    if (
      response.status === 401 &&
      !path.startsWith("/v1/auth/login") &&
      !path.startsWith("/v1/auth/me") &&
      !path.startsWith("/v1/branding")
    ) {
      csrfToken = "";
      unauthorizedHandler?.();
    }
    throw new ApiError(response.status, message, code);
  }

  return data as T;
}

export const api = {
  get<T>(path: string): Promise<T> {
    return request<T>("GET", path);
  },
  post<T>(path: string, body?: unknown, options?: RequestOptions): Promise<T> {
    return request<T>("POST", path, body, options);
  },
  patch<T>(path: string, body?: unknown): Promise<T> {
    return request<T>("PATCH", path, body);
  },
  put<T>(path: string, body?: unknown): Promise<T> {
    return request<T>("PUT", path, body);
  },
  delete<T>(path: string): Promise<T> {
    return request<T>("DELETE", path);
  },
};

export function apiErrorMessage(error: unknown): string {
  if (error instanceof Error && error.message) {
    return error.message;
  }
  return "Unexpected error";
}
