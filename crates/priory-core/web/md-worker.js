// Parses agent markdown off the page's thread, so md.js can stop a text that takes too long.
import { treeOf } from "./md.js";

self.onmessage = ({ data }) => self.postMessage(treeOf(data));
self.postMessage("ready");
