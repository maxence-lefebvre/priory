import { AskDrawer, AskPage, asksHeld, asksKey } from "../pages/Asks.jsx";

// The Desk took the Asks list; `/asks/{id}` still opens one ask.
export const asks = {
  name: "asks",
  Detail: AskPage,
  Drawer: AskDrawer,
  key: asksKey,
  held: asksHeld,
};
