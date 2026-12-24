import type { Preview } from "../electron/workbench";
import type { UiLanguage } from "./i18n";

const kindLabels = {
  text:        { "en-US": "Text", "zh-CN": "文本" },
  markdown:    { "en-US": "Markdown", "zh-CN": "Markdown" },
  image:       { "en-US": "Image", "zh-CN": "图片" },
  pdf:         { "en-US": "PDF", "zh-CN": "PDF" },
  html:        { "en-US": "HTML", "zh-CN": "HTML" },
  unsupported: { "en-US": "No preview", "zh-CN": "无法预览" },
} satisfies Record<Preview["kind"], Record<UiLanguage, string>>;

/** Only format already reported metadata; do not infer kind or size from the file. */
export function formatFilePreviewMetadata(preview: { kind: unknown; size: unknown }, language: UiLanguage): string {
  const { kind, size } = preview;
  const kindLabel = typeof kind === "string" && Object.hasOwn(kindLabels, kind)
    ? kindLabels[kind as keyof typeof kindLabels][language]
    : language === "en-US" ? "Unknown type" : "类型未知";
  const sizeLabel = typeof size === "number" && Number.isSafeInteger(size) && size >= 0
    ? `${size} B`
    : language === "en-US" ? "Size unknown" : "大小未知";
  return `${kindLabel} · ${sizeLabel}`;
}
