// Add the DOM matchers of jest-dom, for example `toBeInTheDocument`, to the `expect` of Vitest.
import "@testing-library/jest-dom/vitest";

// jsdom does not measure rendered elements.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

if (!Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollIntoView")) {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: () => {} });
}
