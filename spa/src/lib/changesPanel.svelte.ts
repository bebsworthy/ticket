// Whether the "Since your last visit" panel is open (TCK-sscm): kept while
// the reader opens a row's ticket and comes back, per project.

class ChangesPanelState {
  private open = $state<string | null>(null);

  isOpen(code: string): boolean {
    return this.open === code;
  }

  set(code: string, open: boolean): void {
    this.open = open ? code : null;
  }
}

export const changesPanel = new ChangesPanelState();
