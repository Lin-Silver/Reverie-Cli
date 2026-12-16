import type { Processor } from "unified";
import type {} from "remark-parse";

interface CodeNode {
  type: string;
  value?: string;
  children?: CodeNode[];
  position?: { start: { line: number }; end: { line: number; offset: number } };
  data?: { commandFences?: number; hProperties?: Record<string, string | boolean> };
}

// Observe the parser's actual fence tokens. A matching-looking line inside the
// body, a short fence, or EOF is never promoted to a closing fence by the UI.
export function remarkCommandBlocks(this: Processor) {
  const data = this.data();
  const extensions = (data.fromMarkdownExtensions ||= []) as unknown[];
  extensions.push({ enter: { codeFencedFence(this: { stack: CodeNode[] }) {
    const node = this.stack.slice().reverse().find(value => value.type === "code")!;
    node.data ||= {};
    node.data.commandFences = (node.data.commandFences || 0) + 1;
  } } });
  return (tree: CodeNode, file: { value: unknown }) => {
    const source = String(file.value);
    function visit(node: CodeNode) {
      if (node.type === "code") {
        const complete = node.data?.commandFences === 2;
        const end = node.position?.end;
        let ending = "";
        if (complete && node.position && end && end.line > node.position.start.line + 1) {
          const prefix = source.slice(0, end.offset);
          ending = prefix.match(/(\r\n|\r|\n)[^\r\n]*$/)?.[1] || "";
        } else if (!complete && node.position && end && end.line > node.position.start.line + 1) {
          ending = source.slice(0, end.offset).match(/(\r\n|\r|\n)$/)?.[1] || "";
        }
        node.data ||= {};
        node.data.hProperties = { ...node.data.hProperties,
          "data-command-body": (node.value || "") + ending,
          "data-command-complete": complete,
        };
      }
      node.children?.forEach(visit);
    }
    visit(tree);
  };
}
