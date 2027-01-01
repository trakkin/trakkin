/** Gives the focus back when a dialog closes, or to the fallback if the element is gone. */
export function focusReturn(fallbackId?: string) {
  let target: HTMLElement | undefined;

  return {
    remember(element: Element | null = document.activeElement) {
      target = element instanceof HTMLElement && element !== document.body ? element : undefined;
    },
    restore(event?: Event) {
      const fallback = fallbackId ? document.getElementById(fallbackId) : undefined;
      const element = target?.isConnected ? target : fallback;
      if (!element) return;
      event?.preventDefault();
      element.focus();
    },
  };
}
