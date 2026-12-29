/** Do not hide dialog text with a tooltip when the shell moves focus. */
export function focusWithoutHelp(target: HTMLElement | null | undefined) {
  if (!target) return;
  target.dataset.silentFocus = "";
  target.focus({ preventScroll: true });
  delete target.dataset.silentFocus;
}
