import { isCommandError } from "./ipc";
import type { StringKey } from "./strings";

type TranslateFn = (
  key: StringKey,
  vars?: Record<string, string | number>,
) => string;

export function formatCommandError(error: unknown, t: TranslateFn): string {
  if (isCommandError(error)) {
    if (error.code === "not_implemented") {
      return t("errNotImplemented");
    }
    if (error.code === "invalid") {
      return t("errInvalid", { message: error.message });
    }
    if (error.code === "port") {
      return t("errPort", { message: error.message });
    }
    return t("errGeneric", { message: error.message });
  }
  return t("errGeneric", { message: String(error) });
}
