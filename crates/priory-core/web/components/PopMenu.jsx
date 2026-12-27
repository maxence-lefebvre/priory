// Every popup menu, on Base UI's Menu: arrow keys walk it, Esc and a tap outside close it, and it
// hands the focus back to its button. Modal, so the tap that closes it presses nothing under it.
import { Menu } from "@base-ui/react/menu";
import { memo } from "react";

/**
 * The menu: a button with the `trigger` props and `label` inside, then one `MenuItem` or `MenuLink`
 * per act, on the button's `side` and lined up with its `align` edge. `open` and `onOpenChange`
 * make it controlled.
 */
export const PopMenu = memo(function PopMenu({ trigger, label, side = "bottom", align = "start", open, onOpenChange, children }) {
  return (
    <Menu.Root open={open} onOpenChange={onOpenChange}>
      <Menu.Trigger {...trigger}>{label}</Menu.Trigger>
      <Menu.Portal className="cportal">
        <Menu.Positioner className="cpos" side={side} align={align} sideOffset={4} collisionPadding={8}>
          <Menu.Popup className="cpick">{children}</Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
});

/** An act of the menu, which closes it once picked unless `stay`. */
export const MenuItem = memo(function MenuItem({ onClick, disabled = false, stay = false, children, ...rest }) {
  return <Menu.Item onClick={onClick} disabled={disabled} closeOnClick={!stay} {...rest}>{children}</Menu.Item>;
});

/** A page the menu opens. */
export const MenuLink = memo(function MenuLink({ href, children }) {
  return <Menu.LinkItem href={href} closeOnClick>{children}</Menu.LinkItem>;
});
