import { exportLogs, exportLogsContent } from "./api.js";
import { isTauri } from "./ipc.js";
import { locale } from "../stores/locale.svelte.js";

/**
 * Save the full diagnostic log bundle via native Save dialog on desktop or
 * browser file download in web mode. Returns `false` if the user cancelled.
 */
export async function exportDiagnosticLogsFile(): Promise<boolean> {
  if (isTauri) {
    const { save: saveDialog } = await import("@tauri-apps/plugin-dialog");
    const destination = await saveDialog({
      title: locale.t("settings.about.save_dialog_title"),
      defaultPath: "mooshieui-diagnostics.log",
      filters: [{ name: locale.t("settings.about.log_files_filter"), extensions: ["log", "txt"] }],
    });
    if (!destination) return false;
    await exportLogs(destination);
    return true;
  }

  const content = await exportLogsContent();
  const blob = new Blob([content], { type: "text/plain" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = "mooshieui-diagnostics.log";
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
  return true;
}
