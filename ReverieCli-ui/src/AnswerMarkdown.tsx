import { Children, isValidElement, memo, createContext, useContext, useMemo, useRef, type ReactNode } from "react";
import ReactMarkdown, { defaultUrlTransform, type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { parseFileLink } from "./file-links";
import { parseAnswerBlock, answerExternalUrl } from "./answer-blocks";
import { AnswerExternalLink, AnswerImage, RichAnswer } from "./RichAnswer";
import { useI18n } from "./i18n";
import "./answer-markdown.css";
import { AnswerCodeBlock } from "./AnswerCodeBlock";
import { remarkCommandBlocks } from "./markdown-command-blocks";
import { sameCommandOwner, type MarkdownCommandOwner } from "./markdown-command";

const isFile = (href: string) => !/^[a-z][a-z\d+.-]*:/i.test(href) || /^(?:file:\/\/|[a-z]:[\\/])/i.test(href);

const AnswerStreamingContext = createContext(false);
const AnswerCommandOwnerContext = createContext<MarkdownCommandOwner | undefined>(undefined);
const AnswerCommandsContext = createContext(false);
const MarkdownDocument = memo(ReactMarkdown);
type MarkdownNode = { type: string; value?: string; children?: MarkdownNode[] };
function remarkVisibleLineBreaks() {
  return function visit(node: MarkdownNode) {
    if (!node.children) return;
    node.children = node.children.flatMap(child => {
      if (child.type === "text" && child.value?.includes("\n")) {
        return child.value.split("\n").flatMap((value,index) => [...(index ? [{type:"break"}] : []), {...child,value}]);
      }
      visit(child);
      return [child];
    });
  };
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
        return <div className="answer-table-scroll" role="region" aria-label={t("表格")} tabIndex={0}><table>{tableChildren}</table></div>;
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
        return <AnswerCodeBlock key={JSON.stringify([lastOwner.current, body])} body={body} label={label} complete={code?.props["data-command-complete"] === true} owner={owner} commands={commands}>{codeChildren}</AnswerCodeBlock>;
      },
};

export const AnswerMarkdown = memo(function AnswerMarkdown({ children, streaming = false, commandOwner, commands = Boolean(commandOwner) }: { children: string; streaming?: boolean; commandOwner?: MarkdownCommandOwner; commands?: boolean }) {
  return <AnswerStreamingContext.Provider value={streaming}><AnswerCommandOwnerContext.Provider value={commandOwner}><AnswerCommandsContext.Provider value={commands}><div className="markdown answer-markdown"><MarkdownDocument remarkPlugins={markdownPlugins}
    urlTransform={transformAnswerUrl}
    components={components}>{children}</MarkdownDocument></div></AnswerCommandsContext.Provider></AnswerCommandOwnerContext.Provider></AnswerStreamingContext.Provider>;
});
