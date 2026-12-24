import { memo, useId, useState, type ReactNode } from "react";
import { ArrowUpRight, Globe, ImageOff } from "lucide-react";
import { answerExternalUrl, answerImageUrl, isAnswerNumericText, type AnswerBadge, type AnswerBlock, type AnswerCell, type AnswerLink } from "./answer-blocks";
import { useI18n } from "./i18n";
import { AnswerTableScroll } from "./AnswerTableScroll";

export function AnswerExternalLink({ url, children, className }: { url: string; children: ReactNode; className?: string }) {
  const href = answerExternalUrl(url);
  if (!href) return <span className={className}>{children}</span>;
  return <a href={href} className={className} rel="noreferrer noopener" onClick={event => {
    event.preventDefault();
    void window.reverie.openExternal(href);
  }}>{children}<ArrowUpRight size={13} aria-hidden="true" /></a>;
}

function Badge({ value }: { value: AnswerBadge }) {
  return <span className={`answer-badge answer-badge-${value.tone || "neutral"}`}>{value.text}</span>;
}

function CardHeading({ title, ordinal, badge }: { title: string; ordinal?: number; badge?: AnswerBadge }) {
  // A zero-width wrap hint alone has no visible heading; preserve real titles verbatim.
  const hasTitle = /[^\s\u200B]/u.test(title);
  if (!hasTitle && ordinal === undefined && !badge) return null;
  return <div className="answer-card-heading">
    {hasTitle ? <h3>{ordinal === undefined ? title : `${ordinal}. ${title}`}</h3>
      : ordinal !== undefined ? <span className="answer-card-number">{ordinal}.</span> : null}
    {badge && <Badge value={badge} />}
  </div>;
}

function Cell({ value }: { value: AnswerCell }) {
  const { t } = useI18n();
  if (isAnswerNumericText(value)) return <span className="answer-number">{value.text}</span>;
  if (typeof value === "object" && value !== null) return <Badge value={value} />;
  return value === null ? <span className="answer-empty">—</span> : typeof value === "boolean" ? t(value ? "是" : "否") : String(value);
}

function AnswerImageFallback({ alt, className }: { alt: string; className: string }) {
  const { t } = useI18n();
  const label = alt.trim() ? alt : t("图片无法显示");
  return <span className={`answer-image-fallback ${className}`} role="img" aria-label={label}><ImageOff size={22} aria-hidden="true" /><span>{label}</span></span>;
}
function AnswerImageSource({ src, alt, className }: { src: string; alt: string; className: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return <AnswerImageFallback alt={alt} className={className} />;
  return <img className={className} src={src} alt={alt} loading="lazy" decoding="async" referrerPolicy="no-referrer" crossOrigin="anonymous" onError={() => setFailed(true)} />;
}
export function AnswerImage({ url, alt, className = "" }: { url: string; alt: string; className?: string }) {
  const src = answerImageUrl(url);
  // One rendered source owns one image node and its failure. Unchanged sources
  // do not retry, and a late error from an older node cannot retire the new one.
  return src ? <AnswerImageSource key={src} src={src} alt={alt} className={className} /> : <AnswerImageFallback alt={alt} className={className} />;
}

function declaredLinkText(link: AnswerLink): string {
  if (link.label.trim()) return link.label;
  const href = answerExternalUrl(link.url);
  // Use only the hostname of a link the renderer would already accept.
  // Do not expose the destination's path, query or fragment as its label.
  return href ? new URL(href).hostname : link.label;
}

function Sources({ items }: { items: AnswerLink[] }) {
  const { t } = useI18n();
  return <div className="answer-sources" role="group" aria-label={t("来源")}>
    {items.map((item, index) => <AnswerExternalLink className="answer-source" key={index} url={item.url}><Globe size={12} aria-hidden="true" /><span>{declaredLinkText(item)}</span></AnswerExternalLink>)}
  </div>;
}

function isLongSingleLineMetric(value: string | number): boolean {
  const text = String(value);
  // A multiline value uses the normal pre-wrap style, not the nowrap scroller.
  return text.length > 10 && !/[\r\n]/.test(text);
}

export const RichAnswer = memo(function RichAnswer({ block }: { block: AnswerBlock }) {
  const { t } = useI18n();
  const titleId = useId();
  const captionId = `${titleId}-caption`;
  const emptyId = `${titleId}-empty`;
  if (block.type === "metrics") return <dl className={`answer-metrics${block.items.some(item => isLongSingleLineMetric(item.value)) ? " answer-metrics-has-long-values" : ""}`}>
    {block.items.map((item, index) => {
      const longValue = isLongSingleLineMetric(item.value);
      return <div className="answer-metric" key={index}><dt>{item.label}</dt><dd className={longValue ? "answer-metric-value-long" : undefined} tabIndex={longValue ? 0 : undefined}>{item.value}</dd>{item.detail && <small>{item.detail}</small>}</div>;
    })}
  </dl>;
  if (block.type === "sources") return <Sources items={block.items} />;
  if (block.type === "table") {
    const title = block.title?.trim() ? block.title : undefined;
    const caption = block.caption?.trim() ? block.caption : undefined;
    return <section className="answer-table-section">
    {title && <h3 id={titleId}>{title}</h3>}
    <AnswerTableScroll label={title || caption ? undefined : t("表格")} labelledBy={title ? titleId : caption ? captionId : undefined} describedBy={block.rows.length === 0 ? emptyId : undefined}>
      <table className="answer-table">{caption && <caption id={captionId}>{caption}</caption>}{block.columns.length > 0 && <thead><tr>{block.columns.map((column, index) => <th scope="col" key={index}>{column}</th>)}</tr></thead>}
        <tbody>{block.rows.map((row, index) => <tr key={index}>{row.map((value, column) => <td key={column}><Cell value={value} /></td>)}</tr>)}</tbody>
      </table>
      {!block.rows.length && <p id={emptyId} className="answer-table-empty">{t("暂无数据")}</p>}
    </AnswerTableScroll>
  </section>;
  }
  return <div className="answer-cards">{block.items.map((item, index) => <article className={`answer-card${item.image ? " answer-card-with-image" : ""}`} key={index}>
    {item.image && <AnswerImage className="answer-card-image" url={item.image.url} alt={item.image.alt} />}
    <div className="answer-card-content"><CardHeading title={item.title} ordinal={block.numbered ? index + 1 : undefined} badge={item.badge} />
      <p>{item.description}</p>{item.details?.map((detail, detailIndex) => <p key={detailIndex}>{detail}</p>)}
      {Boolean(item.sources?.length) && <Sources items={item.sources!} />}
      {Boolean(item.links?.length) && <div className="answer-card-links">{item.links!.map((itemLink, linkIndex) => <AnswerExternalLink key={linkIndex} url={itemLink.url}>{declaredLinkText(itemLink)}</AnswerExternalLink>)}</div>}
    </div>
  </article>)}</div>;
});
