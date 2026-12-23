/** No motion: Windows asks for less of it, or the person is at the keyboard, where everything is there at once. */
export const still = () => document.documentElement.dataset.input === "keyboard" || !window.matchMedia?.("(prefers-reduced-motion: no-preference)").matches;
