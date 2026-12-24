import { Children, isValidElement, memo, createContext, useContext, useMemo, useRef, useId, type ReactNode } from "react";
import ReactMarkdown, { defaultUrlTransform, type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { parseFileLink } from "./file-links";
import { parseAnswerBlock, answerExternalUrl } from "./answer-blocks";
import { AnswerExternalLink, AnswerImage, RichAnswer } from "./RichAnswer";
import { useI18n } from "./i18n";
import "./answer-markdown.css";
import { AnswerCodeBlock } from "./AnswerCodeBlock";
import { AnswerTableScroll } from "./AnswerTableScroll";
import { remarkCommandBlocks } from "./markdown-command-blocks";
import { presentTaskCheckboxNames } from "./markdown-task-accessibility";
import { sameCommandOwner, type MarkdownCommandOwner } from "./markdown-command";

const isFile = (href: string) => !/^[a-z][a-z\d+.-]*:/i.test(href) || /^(?:file:\/\/|[a-z]:[\\/])/i.test(href);

const AnswerStreamingContext = createContext(false);
const AnswerCommandOwnerContext = createContext<MarkdownCommandOwner | undefined>(undefined);
const AnswerCommandsContext = createContext(false);
const MarkdownDocument = memo(ReactMarkdown);
type MarkdownNode = {
  type: string; value?: string; children?: MarkdownNode[]; align?: unknown[];
  position?: { start: { offset?: number }; end: { offset?: number } };
  data?: { hName?: string; hProperties?: Record<string, unknown> };
};
function remarkVisibleLineBreaks() {
  function visit(node: MarkdownNode, inTableCell: boolean) {
    if (!node.children) return;
    const inCell = inTableCell || node.type === "tableCell";
    node.children = node.children.flatMap(child => {
      // GFM rows are single source lines. Recognize only a standalone,
      // attribute-free break token inside a cell; never parse arbitrary HTML.
      if (inCell && child.type === "html" && /^<br(?: ?\/)?>$/i.test(child.value ?? "")) {
        return [{ type: "break" }];
      }
      if (child.type === "text" && typeof child.value === "string" && /[\r\n]/.test(child.value)) {
        return child.value.split(/\r\n?|\n/).flatMap((value,index) => [...(index ? [{type:"break"}] : []), {...child,value}]);
      }
      visit(child, inCell);
      return [child];
    });
  }
  return (root: MarkdownNode) => visit(root, false);
}
// GFM produces its own reference/backreference anchors and a footnote list.
// In this display, those are reading annotations, not file links or actions.
// Scope their definition IDs per rendered message so repeated labels cannot
// describe a reference using another message's footnote.
type FootnoteNode = { type: string; tagName?: string; value?: string; properties?: Record<string, unknown>; children?: FootnoteNode[] };
function presentFootnotes(tree: FootnoteNode, scope: string, label: string) {
  const scoped = (id: string) => scope + "-" + id;
  function visit(node: FootnoteNode, inFootnotes = false) {
    const props = node.properties;
    if (node.type === "element" && props) {
      const section = node.tagName === "section" && props.dataFootnotes === true;
      inFootnotes ||= section;
      if (node.tagName === "a" && props.dataFootnoteRef === true && typeof props.href === "string" && props.href.startsWith("#user-content-fn-")) {
        node.tagName = "span";
        node.properties = { className: ["answer-footnote-reference"], ariaDescribedBy: [scoped(props.href.slice(1))] };
        node.children = [{ type: "text", value: "[" }, ...(node.children ?? []), { type: "text", value: "]" }];
      } else if (inFootnotes && node.tagName === "a" && Object.hasOwn(props, "dataFootnoteBackref") && typeof props.href === "string" && props.href.startsWith("#user-content-fnref-")) {
        node.tagName = "span";
        // Retain the visual reference marker, but never announce it as a return action.
        node.properties = { className: ["answer-footnote-backreference"], ariaHidden: true };
      } else if (section) {
        props.ariaLabelledBy = [scoped("footnote-label")];
      } else if (inFootnotes && node.tagName === "li" && typeof props.id === "string" && props.id.startsWith("user-content-fn-")) {
        props.id = scoped(props.id);
      } else if (inFootnotes && node.tagName === "h2" && props.id === "footnote-label") {
        props.id = scoped("footnote-label");
        props.className = ["answer-footnote-heading"];
        node.children = [{ type: "text", value: label }];
      }
    }
    for (const child of node.children ?? []) visit(child, inFootnotes);
  }
  visit(tree);
}
// GFM renders only as many cells as there are header columns. A surplus cell
// in a model's irregular row would silently disappear from the table. Keep
// the standard table and retain the exact affected source rows as inert text.
function presentTableOverflow(tree: MarkdownNode, source: unknown, notice: string) {
  if (typeof source !== "string") return;
  const markdown = source;
  function visit(node: MarkdownNode) {
    if (!node.children) return;
    node.children = node.children.flatMap(child => {
      visit(child);
      if (child.type !== "table" || !Array.isArray(child.align)) return [child];
      const rawRows: string[] = [];
      for (const row of child.children ?? []) {
        if (row.type !== "tableRow" || (row.children?.length ?? 0) <= child.align.length) continue;
        const start = row.position?.start.offset, end = row.position?.end.offset;
        if (typeof start === "number" && typeof end === "number" && start >= 0 && end > start && end <= markdown.length) {
          rawRows.push(markdown.slice(start, end));
        }
      }
      if (!rawRows.length) return [child];
      return [child,
        { type: "paragraph", data: { hProperties: { role: "note" } }, children: [{ type: "text", value: notice }] },
        // Not a Markdown code fence: no command metadata or link nodes.
        { type: "paragraph", data: { hName: "pre" }, children: [{ type: "text", value: rawRows.join("\n") }] },
      ];
    });
  }
  visit(tree);
}
const markdownPlugins = [remarkGfm, remarkCommandBlocks, remarkVisibleLineBreaks];
const transformAnswerUrl = (value: string) => isFile(value) ? value : defaultUrlTransform(value);

const components: Components = {
      a: ({ href, children: linkChildren }) => {
        if (href && answerExternalUrl(href)) return <AnswerExternalLink url={href}>{linkChildren}</AnswerExternalLink>;
        const file = href && isFile(href) ? parseFileLink(href) : null;
        if (!file) return <span>{linkChildren}</span>;
        return <a href={href} onClick={event => { event.preventDefault(); window.dispatchEvent(new CustomEvent("reverie:file-open", { detail: file })); }}>{linkChildren}</a>;
      },
      img: ({ src, alt }) => <AnswerImage url={src || ""} alt={alt || ""} />,
      table: function AnswerTable({ children: tableChildren }) {
        const { t } = useI18n();
        return <AnswerTableScroll label={t("表格")}><table>{tableChildren}</table></AnswerTableScroll>;
      },
      th: ({ children: heading, ...props }) => <th style={props.style} scope="col">{heading}</th>,
      code: ({ children, className }) => <code className={className}>{children}</code>,
      pre: function AnswerPre({ children: codeChildren }) {
        const streaming = useContext(AnswerStreamingContext);
        const owner = useContext(AnswerCommandOwnerContext);
        const commands = useContext(AnswerCommandsContext);
        const lastOwner = useRef(owner);
        if (owner && (!lastOwner.current || !sameCommandOwner(lastOwner.current, owner))) lastOwner.current = owner;
        const { t } = useI18n();
        const elements = Children.toArray(codeChildren);
        const code = elements.length === 1 && isValidElement<{ className?: string; children?: ReactNode; "data-command-body"?: string; "data-command-complete"?: boolean }>(elements[0]) ? elements[0] : null;
        const raw = code?.props.className === "language-reverie-ui" && typeof code.props.children === "string" ? code.props.children : null;
        const block = useMemo(() => raw === null ? null : parseAnswerBlock(raw), [raw]);
        if (raw !== null) {
          if (block) return <RichAnswer block={block} />;
          if (streaming) return <p className="answer-block-pending" role="status">{t("正在整理内容…")}</p>;
          return <div className="answer-block-fallback"><p>{t("此内容暂时无法排版，原始内容已保留。")}</p><pre>{codeChildren}</pre></div>;
        }
        const body = code?.props["data-command-body"];
        if (typeof body !== "string") return <pre>{codeChildren}</pre>;
        const label = code?.props.className?.replace(/^language-/, "") || "";
        return <AnswerCodeBlock key={JSON.stringify([lastOwner.current, body])} body={body} label={label} complete={code?.props["data-command-complete"] === true} streaming={streaming} owner={owner} commands={commands}>{codeChildren}</AnswerCodeBlock>;
      },
};

export const AnswerMarkdown = memo(function AnswerMarkdown({ children, streaming = false, commandOwner, commands = Boolean(commandOwner) }: { children: string; streaming?: boolean; commandOwner?: MarkdownCommandOwner; commands?: boolean }) {
  const footnoteScope = useId();
  const { language } = useI18n();
  const displayPlugins = useMemo(() => [...markdownPlugins, () => (tree: MarkdownNode, file: { value: unknown }) =>
    presentTableOverflow(tree, file.value, language === "zh-CN"
      ? "表格有超出表头的单元格，以下保留原始行，避免遗漏内容。"
      : "Some rows have more cells than the header. Original rows are shown below to preserve all content.")], [language]);
  const passiveHtmlPlugins = useMemo(() => [() => (tree: FootnoteNode) => {
    presentTaskCheckboxNames(tree, footnoteScope, language === "zh-CN" ? "待办项" : "Checklist item");
    presentFootnotes(tree, footnoteScope, language === "zh-CN" ? "脚注" : "Footnotes");
  }], [footnoteScope, language]);
  return <AnswerStreamingContext.Provider value={streaming}><AnswerCommandOwnerContext.Provider value={commandOwner}><AnswerCommandsContext.Provider value={commands}><div className="markdown answer-markdown"><MarkdownDocument remarkPlugins={displayPlugins} rehypePlugins={passiveHtmlPlugins}
    urlTransform={transformAnswerUrl}
    components={components}>{children}</MarkdownDocument></div></AnswerCommandsContext.Provider></AnswerCommandOwnerContext.Provider></AnswerStreamingContext.Provider>;
});
