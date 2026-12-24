type TaskNode = {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: TaskNode[];
};

const INLINE = new Set(["a", "code", "del", "em", "span", "strong"]);
const isElement = (node: TaskNode | undefined, tagName: string) => node?.type === "element" && node.tagName === tagName;
const firstContent = (items: TaskNode[]) => items.findIndex(node => node.type !== "text" || Boolean(node.value?.trim()));

function ownInline(node: TaskNode): boolean {
  if (node.type === "text" || isElement(node, "br") || isElement(node, "img")) return true;
  return node.type === "element" && Boolean(node.tagName && INLINE.has(node.tagName)) &&
    node.properties?.dataFootnoteRef !== true && (node.children ?? []).every(ownInline);
}

function containsDirectText(node: TaskNode): boolean {
  return node.type === "text" ? Boolean(node.value?.trim()) : (node.children ?? []).some(containsDirectText);
}

/** Name only the inert checkbox inserted by the GFM task-item handler. */
export function presentTaskCheckboxNames(tree: TaskNode, idScope: string, fallback: string): void {
  let taskIndex = 0;
  const visit = (node: TaskNode) => {
    const className = node.properties?.className;
    if (isElement(node, "li") && Array.isArray(className) && className.includes("task-list-item")) {
      const children = node.children ?? [];
      const first = children[firstContent(children)];
      // Tight lists put the checkbox in the list item, loose lists in its first paragraph.
      const content = isElement(first, "p") ? first?.children ?? [] : children;
      const start = firstContent(content);
      const checkbox = content[start];
      const props = checkbox?.properties;
      if (isElement(checkbox, "input") && props?.type === "checkbox" && props.disabled === true &&
          typeof props.checked === "boolean") {
        const labelId = idScope + "-task-label-" + ++taskIndex;
        if (props.ariaLabel === undefined && props.ariaLabelledBy === undefined) {
          let end = start + 1;
          while (end < content.length && ownInline(content[end])) end++;
          const label = content.slice(start + 1, end);
          if (label.some(containsDirectText)) {
            // Reuse the existing inline nodes. No duplicate text or borrowed child label.
            content.splice(start + 1, label.length, {type: "element", tagName: "span", properties: {id: labelId}, children: label});
            props.ariaLabelledBy = [labelId];
          } else props.ariaLabel = fallback;
        }
      }
    }
    for (const child of node.children ?? []) visit(child);
  };
  visit(tree);
}