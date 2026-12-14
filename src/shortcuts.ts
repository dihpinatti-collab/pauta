export function setupShortcuts(handlers: {
  onNext: () => void;
  onPrev: () => void;
  onArchive: () => void;
  onFocusSearch: () => void;
  onEscape: () => void;
  onToggleAgent: () => void;
  onDelete: () => void;
}): void {
  window.addEventListener("keydown", (e) => {
    const target = e.target as HTMLElement | null;
    const inInput =
      target &&
      (target.tagName === "INPUT" ||
        target.tagName === "TEXTAREA" ||
        target.tagName === "SELECT" ||
        target.isContentEditable);

    if (e.key === "Escape") {
      handlers.onEscape();
      return;
    }

    // Ctrl+J abre e fecha a gaveta da Reunião.
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "j") {
      e.preventDefault();
      handlers.onToggleAgent();
      return;
    }

    if (inInput) return;

    if (e.key === "/") {
      e.preventDefault();
      handlers.onFocusSearch();
      return;
    }

    if (e.key === "Delete") {
      e.preventDefault();
      handlers.onDelete();
      return;
    }

    if (e.key === "e") {
      e.preventDefault();
      handlers.onArchive();
      return;
    }

    if (e.key === "j" || e.key === "ArrowDown") {
      e.preventDefault();
      handlers.onNext();
      return;
    }

    if (e.key === "k" || e.key === "ArrowUp") {
      e.preventDefault();
      handlers.onPrev();
    }
  });
}
