import type { TranslationValues, UiLanguage } from './i18n';

/** Summarize the stored count from an existing SessionInfo reply; do not
 * infer a total from visible messages, coerce old fields, or turn unknown into zero. */
export function formatSessionListSummary(
  count: unknown,
  time: string,
  language: UiLanguage,
  t: (key: string, values?: TranslationValues) => string,
): string {
  if (typeof count === 'number' && Number.isSafeInteger(count) && count >= 0) {
    if (language === 'en-US' && count === 1) return '1 message · ' + time;
    return t('session.count', { count, time });
  }
  return (language === 'zh-CN' ? '消息数未确认' : 'Message count unconfirmed') + ' · ' + time;
}