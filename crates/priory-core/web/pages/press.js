// A small document for tests that draw a part with React's client renderer and press it: elements,
// text, attributes, focus, listeners and events that bubble. It holds what React DOM and the parts
// under test call, no layout and no CSS.

class Node {
  constructor(document, nodeType, nodeName) {
    this.ownerDocument = document;
    this.nodeType = nodeType;
    this.nodeName = nodeName;
    this.childNodes = [];
    this.parentNode = null;
    this.listeners = new Map();
  }
  get firstChild() { return this.childNodes[0] ?? null; }
  get lastChild() { return this.childNodes.at(-1) ?? null; }
  get nextSibling() { const at = this.parentNode?.childNodes.indexOf(this) ?? -1; return at < 0 ? null : this.parentNode.childNodes[at + 1] ?? null; }
  get previousSibling() { const at = this.parentNode?.childNodes.indexOf(this) ?? -1; return at <= 0 ? null : this.parentNode.childNodes[at - 1]; }
  get parentElement() { return this.parentNode?.nodeType === 1 ? this.parentNode : null; }
  get isConnected() { let node = this; while (node.parentNode) node = node.parentNode; return node === this.ownerDocument; }
  appendChild(child) { return this.insertBefore(child, null); }
  insertBefore(child, before) {
    child.parentNode?.removeChild(child);
    const at = before ? this.childNodes.indexOf(before) : -1;
    if (at < 0) this.childNodes.push(child); else this.childNodes.splice(at, 0, child);
    child.parentNode = this;
    return child;
  }
  removeChild(child) {
    const at = this.childNodes.indexOf(child);
    if (at >= 0) this.childNodes.splice(at, 1);
    child.parentNode = null;
    if (this.ownerDocument.activeElement && !this.ownerDocument.activeElement.isConnected) this.ownerDocument.activeElement = this.ownerDocument.body;
    return child;
  }
  contains(other) { for (let node = other; node; node = node.parentNode) if (node === this) return true; return false; }
  get textContent() { return this.nodeType === 3 ? this.data : this.childNodes.map((child) => child.textContent).join(""); }
  set textContent(text) {
    if (this.nodeType === 3) { this.data = String(text); return; }
    for (const child of [...this.childNodes]) this.removeChild(child);
    if (text !== "" && text != null) this.appendChild(this.ownerDocument.createTextNode(String(text)));
  }
  get nodeValue() { return this.nodeType === 3 ? this.data : null; }
  set nodeValue(text) { if (this.nodeType === 3) this.data = String(text); }
  addEventListener(type, listener, options) {
    const capture = typeof options === "boolean" ? options : Boolean(options?.capture);
    const key = `${type} ${capture}`;
    if (!this.listeners.has(key)) this.listeners.set(key, new Set());
    this.listeners.get(key).add(listener);
  }
  removeEventListener(type, listener, options) {
    const capture = typeof options === "boolean" ? options : Boolean(options?.capture);
    this.listeners.get(`${type} ${capture}`)?.delete(listener);
  }
  dispatchEvent(event) {
    const path = [];
    for (let node = this; node; node = node.parentNode ?? (node === node.ownerDocument ? node.defaultView : null)) path.push(node);
    event.target = this;
    const run = (node, capture) => {
      event.currentTarget = node;
      for (const listener of [...(node.listeners?.get(`${event.type} ${capture}`) ?? [])]) {
        if (typeof listener === "function") listener.call(node, event); else listener.handleEvent(event);
        if (event.immediateStopped) return;
      }
    };
    event.eventPhase = 1;
    for (const node of [...path].reverse()) { if (event.stopped) break; run(node, true); }
    event.eventPhase = 3;
    if (event.bubbles || path.length === 1) for (const node of path) { if (event.stopped) break; run(node, false); }
    return !event.defaultPrevented;
  }
}

class Element extends Node {
  constructor(document, tag) {
    super(document, 1, tag.toUpperCase());
    this.tagName = this.nodeName;
    this.localName = tag;
    this.namespaceURI = "http://www.w3.org/1999/xhtml";
    this.attributes = new Map();
    const style = {};
    this.style = new Proxy(style, { get: (box, name) => (name === "setProperty" ? (key, value) => { box[key] = value; } : name === "removeProperty" ? (key) => { delete box[key]; } : box[name] ?? ""), set: (box, name, value) => { box[name] = value; return true; } });
  }
  setAttribute(name, value) { this.attributes.set(name, String(value)); }
  getAttribute(name) { return this.attributes.has(name) ? this.attributes.get(name) : null; }
  hasAttribute(name) { return this.attributes.has(name); }
  removeAttribute(name) { this.attributes.delete(name); }
  setAttributeNS(_, name, value) { this.setAttribute(name, value); }
  removeAttributeNS(_, name) { this.removeAttribute(name); }
  get id() { return this.getAttribute("id") ?? ""; }
  set id(value) { this.setAttribute("id", value); }
  get className() { return this.getAttribute("class") ?? ""; }
  set className(value) { this.setAttribute("class", value); }
  get classList() { const names = () => this.className.split(/\s+/).filter(Boolean); return { contains: (name) => names().includes(name), add: (name) => { if (!names().includes(name)) this.className = [...names(), name].join(" "); }, remove: (name) => { this.className = names().filter((each) => each !== name).join(" "); }, toggle: (name, on = !names().includes(name)) => { if (on) this.classList.add(name); else this.classList.remove(name); return on; } }; }
  get children() { return this.childNodes.filter((child) => child.nodeType === 1); }
  get innerText() { return this.textContent; }
  // A field's value: what React set, else its default, else, for a textarea, its text.
  get value() { return this.ownValue ?? this.defaultValue ?? (this.localName === "textarea" ? this.textContent : ""); }
  set value(text) { this.ownValue = String(text); }
  get form() { return ["input", "textarea", "button", "select"].includes(this.localName) ? this.closest("form") : undefined; }
  focus() { this.ownerDocument.activeElement = this; }
  setSelectionRange(start, end) { [this.selectionStart, this.selectionEnd] = [start, end]; }
  blur() { if (this.ownerDocument.activeElement === this) this.ownerDocument.activeElement = this.ownerDocument.body; }
  click() { if (this.disabled) return; this.dispatchEvent(event("click")); }
  getBoundingClientRect() { return { top: 0, bottom: 0, left: 0, right: 0, width: 0, height: 0 }; }
  scrollIntoView() {}
  closest(selector) { for (let node = this; node?.nodeType === 1; node = node.parentNode) if (matches(node, selector)) return node; return null; }
  matches(selector) { return matches(this, selector); }
  querySelector(selector) { return this.querySelectorAll(selector)[0] ?? null; }
  querySelectorAll(selector) { const found = []; const walk = (node) => { for (const child of node.childNodes) if (child.nodeType === 1) { if (matches(child, selector)) found.push(child); walk(child); } }; walk(this); return found; }
}

// One compound selector, or a list of them, of tag, #id, .class and [attr] or [attr="value"] parts,
// with descendant combinators.
function matches(node, selector) {
  return selector.split(",").some((one) => {
    const parts = one.trim().match(/(?:[^\s"[]+|\[[^\]]*\])+/g) ?? [];
    const own = (element, part) => {
      const tag = part.match(/^[a-z][a-z0-9-]*/i)?.[0];
      if (tag && element.localName !== tag.toLowerCase()) return false;
      for (const [, kind, name] of part.matchAll(/([#.])([\w-]+)/g)) if (kind === "#" ? element.id !== name : !element.classList.contains(name)) return false;
      for (const [, name, value] of part.matchAll(/\[([\w-]+)(?:="([^"]*)")?\]/g)) if (value === undefined ? !element.hasAttribute(name) : element.getAttribute(name) !== value) return false;
      return true;
    };
    if (!own(node, parts.at(-1))) return false;
    let at = parts.length - 2;
    for (let up = node.parentNode; at >= 0 && up?.nodeType === 1; up = up.parentNode) if (own(up, parts[at])) at -= 1;
    return at < 0;
  });
}

// A button press, as a person's tap or a key on a focused button makes it. A browser stamps it on
// the page's own clock, `performance.now()`.
function event(type, extra = {}) {
  return {
    type, bubbles: true, cancelable: true, defaultPrevented: false, timeStamp: performance.now(), isTrusted: true,
    preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; }, stopImmediatePropagation() { this.stopped = true; this.immediateStopped = true; },
    ...extra,
  };
}

/** A document with a body, a window to hang it on, and the globals React DOM reads. */
export function makeDocument() {
  const document = new Node(null, 9, "#document");
  document.ownerDocument = null;
  Object.assign(document, {
    createElement: (tag) => new Element(document, tag),
    createElementNS: (_, tag) => new Element(document, tag),
    createTextNode: (text) => Object.assign(new Node(document, 3, "#text"), { data: String(text) }),
    createComment: (text) => Object.assign(new Node(document, 8, "#comment"), { data: String(text) }),
    getElementById: (id) => document.body.querySelector(`#${id}`),
    querySelector: (selector) => document.body.querySelector(selector),
    querySelectorAll: (selector) => document.body.querySelectorAll(selector),
    hidden: false,
    visibilityState: "visible",
  });
  document.documentElement = document.appendChild(new Element(document, "html"));
  document.documentElement.dataset = {};
  document.body = document.documentElement.appendChild(new Element(document, "body"));
  document.activeElement = document.body;
  // Base UI's Menu tells elements apart with instanceof against the window's classes.
  const classes = { Node, Element, HTMLElement: Element, HTMLIFrameElement: class {}, ShadowRoot: class {} };
  document.defaultView = { document, ...classes, addEventListener() {}, removeEventListener() {}, event: undefined };
  for (const [name, type] of Object.entries(classes)) globalThis[name] ??= type;
  globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
  globalThis.MutationObserver ??= class { observe() {} disconnect() {} };
  return document;
}
