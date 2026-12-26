// The Desk card's More, on Base UI's Menu: a menu above its button, at its right edge, which arrow
// keys walk, Esc and a tap outside close, and which hands the focus back to its button. Modal, so
// the tap that closes it presses nothing under it.
import { Menu } from "@base-ui/react/menu";
import { Icon } from "./Icon.jsx";

/** The menu: its button, then one `MoreItem` or `MoreLink` per act. */
export const MoreMenu = ({ children }) => (
  <Menu.Root>
    <Menu.Trigger className="ghost iconbtn" aria-label="More"><Icon name="more" size="s20" /></Menu.Trigger>
    <Menu.Portal className="cportal">
      <Menu.Positioner className="cpos" side="top" align="end" sideOffset={4} collisionPadding={8}>
        <Menu.Popup className="cpick">{children}</Menu.Popup>
      </Menu.Positioner>
    </Menu.Portal>
  </Menu.Root>
);

/** An act of the menu, which closes it once picked. */
export const MoreItem = ({ onClick, children }) => <Menu.Item onClick={onClick}>{children}</Menu.Item>;

/** A page the menu opens. */
export const MoreLink = ({ href, children }) => <Menu.LinkItem href={href} closeOnClick>{children}</Menu.LinkItem>;
