// The title bar (DESIGN.md, Panel chrome): one sticky bar that Work, History, Runbooks, Settings
// and the task page open under, with the page's back link, its title and its views.
import { memo } from "react";
import { Icon } from "./Icon.jsx";

/** `back` is `{ href, label }`; `crumb` sits after the back link, such as a task's key; `children` follow the title. */
export const TitleBar = memo(function TitleBar({ title, back, crumb, kind, children }) {
  return (
    <header className={`titlebar${kind ? ` ${kind}` : ""}`}>
      <div className="tbrow">
        {back ? <a className="tback" href={back.href}><Icon name="chevron-left" size="s20" />{back.label}</a> : null}
        {crumb}
        {title ? <h1>{title}</h1> : null}
        {children}
      </div>
    </header>
  );
});
