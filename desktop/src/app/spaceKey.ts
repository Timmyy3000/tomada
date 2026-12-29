/** Input types that take typed text. Range, checkbox, button and the like do not, so Space plays there. */
const NON_TEXT_INPUTS = new Set(["button", "checkbox", "color", "file", "image", "radio", "range", "reset", "submit"]);

/** Whether Space types into this element: text fields, textareas, selects and contenteditable. */
export function isEditable(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  if (el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement) return true;
  if (el instanceof HTMLInputElement) return !NON_TEXT_INPUTS.has(el.type);
  return el.isContentEditable || !!el.closest('[contenteditable]:not([contenteditable="false"])');
}

/**
 * A press on the timeline or in the viewer leaves the text field that was being written in, so that Space plays. The
 * browser doesn't do it there: those presses are drags of their own. What was typed is kept or saved as on any other
 * leaving. A press in a text field is left alone.
 */
export function leaveField(e: { target: EventTarget | null }): void {
  const at = document.activeElement;
  if (at instanceof HTMLElement && isEditable(at) && !isEditable(e.target) && !at.contains(e.target as Node)) at.blur();
}

/**
 * Whether the focused element sits in a popup that uses Space itself: an open
 * menu (Space checks a radio item) or a popover dialog (Space presses its
 * buttons), or among choices to answer a question with (data-own-space).
 * All are there for a moment and on purpose, so they keep the platform behaviour. Listboxes are not exempt: the Media list selects on
 * focus and previews on Enter or click, so Space is free to play there.
 */
export function ownsSpace(el: EventTarget | null): boolean {
  return el instanceof Element && !!el.closest('[role="menu"], [role="menubar"], [role="dialog"], [data-own-space]');
}

/** An unmodified Space that the editor takes for play/pause, rather than the focused control or field. */
export function isPlaySpace(e: KeyboardEvent): boolean {
  if (e.key !== " " || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return false;
  if (e.isComposing || e.keyCode === 229) return false;
  // A modal is open (shortcuts sheet, dialogs): nothing plays behind it, even if focus fell to <body>.
  if (typeof document !== "undefined" && document.querySelector('[aria-modal="true"]')) return false;
  return !isEditable(e.target) && !ownsSpace(e.target);
}
