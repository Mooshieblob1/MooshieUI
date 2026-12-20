import { isTauri } from "../utils/ipc.js";

export type TerminalLogTab = "comfyui" | "app" | "console";

class TerminalLogStore {
  open = $state(false);
  activeTab = $state<TerminalLogTab>("comfyui");
  unreadErrors = $state(0);
  canView = $state(isTauri);

  openLog(tab?: TerminalLogTab): void {
    if (!this.canView) return;
    if (tab) this.activeTab = tab;
    this.open = true;
    this.unreadErrors = 0;
  }

  toggle(): void {
    if (!this.canView) return;
    if (this.open) {
      this.open = false;
    } else {
      this.openLog();
    }
  }

  close(): void {
    this.open = false;
  }

  noteError(): void {
    if (!this.open && this.canView) {
      this.unreadErrors += 1;
    }
  }
}

export const terminalLog = new TerminalLogStore();
