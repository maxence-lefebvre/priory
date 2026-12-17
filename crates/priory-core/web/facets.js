// Where a facet chip's menu opens: under its chip, from the chip's left edge, unless that crosses
// the panel's right edge. No drawing, no IO but the toggled element's sizes.

/**
 * The side of its chip a menu `width` wide lines up with, inside a panel from `left` to `right`:
 * "start" opens it rightwards from the chip's left edge, "end" leftwards from its right edge. When
 * neither fits, the side with more room wins.
 * @param {{ left: number, right: number }} chip @param {number} width @param {{ left: number, right: number }} panel
 * @returns {"start" | "end"}
 */
export function pickEdge(chip, width, panel) {
  if (chip.left + width <= panel.right) return "start";
  if (chip.right - width >= panel.left) return "end";
  return panel.right - chip.left >= chip.right - panel.left ? "start" : "end";
}

/** A facet's `toggle` handler: on open, sets its menu's `data-edge` to the side `pickEdge` picks. @param {{ currentTarget: HTMLDetailsElement }} event */
export function placePick({ currentTarget: details }) {
  const menu = details.querySelector(".pick");
  const panel = details.closest(".facets");
  if (!details.open || !menu || !panel) return;
  const room = panel.getBoundingClientRect();
  const gutter = parseFloat(getComputedStyle(panel).paddingRight) || 0;
  menu.dataset.edge = pickEdge(details.getBoundingClientRect(), menu.offsetWidth, { left: room.left + gutter, right: room.right - gutter });
}
