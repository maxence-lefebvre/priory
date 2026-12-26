// The factory's name, which opens the factory menu as a sheet over any page (pages/Menu.jsx draws it).
import { memo } from "react";
import { flushSync } from "react-dom";
import { store } from "../store.js";
import { Icon } from "./Icon.jsx";

/** Whether the sheet is open: its list draws, and reads, only then. */
export const menuShown = store(false);
let from = null;
/** The element that opened the sheet, while it is still on the page. */
export const opener = () => (from?.isConnected ? from : null);

/** Opens the menu as a sheet over the page. Another sheet that is open keeps the screen. */
export function openMenu() {
  const dialog = document.getElementById("menu");
  if (document.querySelector("dialog[open]")) return;
  from = document.activeElement;
  flushSync(() => menuShown.set(true));
  dialog.showModal();
  dialog.querySelector("a, button")?.focus();
}

export const MenuButton = memo(function MenuButton({ factory }) {
  return <button type="button" className="fac" data-action="menu-open" aria-haspopup="dialog" onClick={openMenu}><span>{factory ?? "Menu"}</span><Icon name="chevron-down" size="s15" /></button>;
});
