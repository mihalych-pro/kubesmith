import { installContextMenuGuard } from "@/app/context-menu";

/** Dispatches a right click on the element and tells if a listener prevented the default menu. */
function rightClick(element: Element): boolean {
  const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
  element.dispatchEvent(event);
  return event.defaultPrevented;
}

function addElement(html: string): Element {
  const container = document.createElement("div");
  container.innerHTML = html;
  document.body.append(container);
  return container.firstElementChild ?? container;
}

describe("installContextMenuGuard", () => {
  let removeGuard: () => void = () => undefined;

  afterEach(() => {
    removeGuard();
    document.body.innerHTML = "";
  });

  describe("in the desktop app", () => {
    beforeEach(() => {
      removeGuard = installContextMenuGuard("desktop");
    });

    it("blocks the default menu on the page", () => {
      expect(rightClick(addElement("<p>text</p>"))).toBe(true);
    });

    it("keeps the native menu on an input and a textarea", () => {
      expect(rightClick(addElement("<input />"))).toBe(false);
      expect(rightClick(addElement("<textarea></textarea>"))).toBe(false);
    });

    it("keeps the native menu inside a contenteditable element", () => {
      const editor = addElement('<div contenteditable="true"><span>text</span></div>');
      const span = editor.querySelector("span");
      expect(span).not.toBeNull();
      expect(rightClick(span as Element)).toBe(false);
    });

    it("blocks the default menu inside contenteditable false", () => {
      expect(rightClick(addElement('<div contenteditable="false">text</div>'))).toBe(true);
    });

    it("stops blocking after the returned function removes the guard", () => {
      removeGuard();
      expect(rightClick(addElement("<p>text</p>"))).toBe(false);
    });
  });

  describe("in a plain browser", () => {
    beforeEach(() => {
      removeGuard = installContextMenuGuard("browser");
    });

    it("keeps the menu of the browser on the page", () => {
      expect(rightClick(addElement("<p>text</p>"))).toBe(false);
    });
  });
});
