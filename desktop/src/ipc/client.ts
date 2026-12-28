import { invoke } from "@tauri-apps/api/core";

import type { ErrorCode } from "./bindings/ErrorCode";
import type { IpcError } from "./bindings/IpcError";
import type { Request } from "./bindings/Request";
import type { Response } from "./bindings/Response";

type Method = Request["method"];
type Params<M extends Method> =
  Extract<Request, { method: M }> extends { params: infer P } ? [params: P] : [];
type Result<M extends Method> = Extract<Response, { method: M }>["result"];

export class BackendError extends Error {
  readonly code: ErrorCode;

  constructor(error: IpcError) {
    super(error.message);
    this.name = "BackendError";
    this.code = error.code;
  }
}

/** Sends one request to the runtime. Always rejects with a `BackendError`. */
export async function request<M extends Method>(
  method: M,
  ...[params]: Params<M>
): Promise<Result<M>> {
  let response: Response;
  try {
    response = await invoke<Response>("ipc_request", {
      request: params === undefined ? { method } : { method, params },
    });
  } catch (error) {
    throw toBackendError(error);
  }
  if (response.method !== method) {
    throw new BackendError({
      code: "internal",
      message: `Asked for ${method} but received ${response.method}`,
    });
  }
  return response.result as Result<M>;
}

export function toBackendError(error: unknown): BackendError {
  if (error instanceof BackendError) return error;
  if (isIpcError(error)) return new BackendError(error);
  // Tauri itself rejects with plain text, for example when a request cannot be decoded.
  return new BackendError({
    code: "internal",
    message: error instanceof Error ? error.message : String(error),
  });
}

function isIpcError(error: unknown): error is IpcError {
  return typeof error === "object" && error !== null && "code" in error && "message" in error;
}
