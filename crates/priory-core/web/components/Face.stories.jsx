import { seedAvatar } from "../.storybook/framed.jsx";
import { AVATAR_SVG } from "../pages/abbot-fixtures.js";
import { Face } from "./Face.jsx";

const PATH = "/api/abbots/bonjour/avatar";

export default {
  title: "Face",
  component: Face,
  args: { name: "Bonjour", size: "l" },
  render: (args) => <div style={{ display: "flex", gap: 16, padding: 24 }}><Face {...args} /><Face {...args} size="" /></div>,
};

export const Avatar = { args: { path: PATH }, parameters: { seed: (cache) => seedAvatar(cache, PATH, AVATAR_SVG) } };

/** Bytes no browser draws: the face falls back to the first letter. */
export const Broken = { args: { path: PATH }, parameters: { seed: (cache) => seedAvatar(cache, PATH, "not an image") } };

export const NoAvatar = { args: { path: null } };
