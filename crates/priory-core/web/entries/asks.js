import { AskDrawer, AskPage, AsksList, AsksPage, asksHeld, asksKey } from "../pages/Asks.jsx";

export const asks = {
  name: "asks",
  List: AsksList,
  Page: AsksPage,
  Detail: AskPage,
  Drawer: AskDrawer,
  key: asksKey,
  held: asksHeld,
};
