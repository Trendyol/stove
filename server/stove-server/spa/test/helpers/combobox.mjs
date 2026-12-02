// jsdom does not put its DOM constructors or animation frame APIs on the Node global.
export function setupCombobox(window) {
  const { Element, Node, NodeFilter, HTMLInputElement } = window;
  Object.assign(globalThis, { Element, Node, NodeFilter, HTMLInputElement,
    getComputedStyle: window.getComputedStyle.bind(window),
    requestAnimationFrame: window.requestAnimationFrame.bind(window),
    cancelAnimationFrame: window.cancelAnimationFrame.bind(window),
  });
}

export function chooseOption(view, input, name, fireEvent) {
  fireEvent.keyDown(input, { key: "ArrowDown" });
  fireEvent.click(view.getByRole("option", { name }));
}
