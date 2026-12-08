import { visit } from "unist-util-visit";
import type { Link, Root, Text } from "mdast";

export function remarkCitations() {
  return (tree: Root) => {
    visit(tree, "text", (node, index, parent) => {
      if (
        index === undefined ||
        !parent ||
        parent.type === "link" ||
        !("value" in node) ||
        typeof node.value !== "string"
      ) {
        return;
      }

      const citation = /\[(S\d+)\]/g;
      const parts: Array<Text | Link> = [];
      let offset = 0;
      for (const match of node.value.matchAll(citation)) {
        const start = match.index;
        const sourceId = match[1];
        if (start > offset) {
          parts.push({ type: "text", value: node.value.slice(offset, start) });
        }
        const link: Link = {
          type: "link",
          url: `#source:${sourceId}`,
          title: null,
          children: [{ type: "text", value: `[${sourceId}]` }],
        };
        parts.push(link);
        offset = start + match[0].length;
      }
      if (offset === 0) return;
      if (offset < node.value.length) {
        parts.push({ type: "text", value: node.value.slice(offset) });
      }
      parent.children.splice(index, 1, ...parts);
      return index + parts.length;
    });
  };
}
