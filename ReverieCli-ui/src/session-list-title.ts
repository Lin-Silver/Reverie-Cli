import type { UiLanguage } from './i18n';

/** Legacy session metadata can contain a blank title. An on-screen placeholder
 * must not overwrite the stored name or alter filtering or selection. */
export function displaySessionListTitle(name: string, language: UiLanguage): string {
  if (name.trim()) return name;
  return language === 'en-US' ? 'Untitled chat' : '未命名会话';
}