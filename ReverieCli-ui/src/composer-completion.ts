import type { CommandRecord, SkillRecord } from "./types";
import { desktopCommandAvailable } from "./desktop-commands";

export type ComposerToken = { kind: "mention" | "command" | "skill" | "wstyle"; query: string; start: number; end: number; selected?: string[] };
export type CompletionOption = { id: string; kind: "file" | "command" | "skill" | "skills"; label: string; description: string; value: string; disabled?: boolean; badge?: string };

function scopeWords(text: string): string[] | null {
  // Like native WStyle, strip matching quotes before interpreting option tokens.
  if (/[\r\n]/.test(text)) return null;
  const words: string[] = [];
  let word = "", started = false, quote = "";
  for (const ch of text) {
    if (quote) {
      if (ch === quote) quote = "";
      else word += ch;
    } else if (ch === '"' || ch === "'") {
      quote = ch;
      started = true;
    } else if (/\s/.test(ch)) {
      if (started) words.push(word);
      word = "";
      started = false;
    } else {
      word += ch;
      started = true;
    }
  }
  if (quote) return null;
  if (started) words.push(word);
  return words;
}

function wstyleOtherCards(prefix: string, suffix: string, multiple: boolean): string[] | null {
  let global = false, novel = false;
  const selected: string[] = [];
  // Do not join the word lists: an option before the caret cannot take a value after the card.
  for (const part of [prefix, suffix]) {
    const words = scopeWords(part);
    if (!words) return null;
    for (let i = 0; i < words.length; i++) {
      const option = words[i];
      if (option === "--global") {
        if (novel) return null;
        global = true; // Native accepts repeated --global.
      } else if (option === "--novel") {
        const id = words[++i];
        if (global || novel || !id || id.startsWith("--") || /[/\\]/.test(id) || id === "." || id === "..") return null;
        novel = true;
      } else if (multiple && option && !option.startsWith("--")) {
        selected.push(option);
      } else {
        return null;
      }
    }
  }
  return selected;
}

export function composerToken(value: string, caret: number): ComposerToken | null {
  const before = value.slice(0, caret);
  const mention = /(?:^|\s)@([^\s@]*)$/.exec(before);
  if (mention) return { kind: "mention", query: mention[1], start: caret - mention[1].length - 1, end: caret };
  const wstyle = /^\s*\/wstyle\s+(use|add|remove|show)\s+([^\n]*)$/i.exec(before);
  if (wstyle) {
    const query = /[^\s]*$/.exec(wstyle[2])![0];
    const prefix = wstyle[2].slice(0,-query.length || undefined);
    const multiple = wstyle[1].toLowerCase() === "use";
    const after = value.slice(caret);
    const cardTail = /^\S*/.exec(after)![0];
    if ((query + cardTail).startsWith("--") || /["']/.test(query + cardTail)) return null;
    const remainder = after.slice(cardTail.length);
    const selected = wstyleOtherCards(prefix, remainder, multiple);
    if (!selected) return null;
    const spacing = /^[ \t]*/.exec(remainder)![0];
    return { kind: "wstyle", query, start: caret - query.length, end: caret + cardTail.length + spacing.length, selected };
  }
  const skill = /^\s*\/skills?\s+(?:pin\s+|use\s+|add\s+)?([^\n]*)$/i.exec(before);
  if (skill) return { kind: "skill", query: skill[1].replace(/^\$/, ""), start: value.indexOf("/"), end: caret };
  const command = /^\s*\/([^\s/]*)$/.exec(before);
  return command ? { kind: "command", query: command[1], start: value.indexOf("/"), end: caret } : null;
}

export function slashOptions(token: ComposerToken, commands: CommandRecord[], skills: SkillRecord[], full: boolean, translate: (key: string) => string): CompletionOption[] {
  const query = token.query.trim().toLocaleLowerCase();
  const matches = (...values: string[]) => values.some(value => value.toLocaleLowerCase().includes(query));
  if (token.kind === "wstyle") return commands.filter(command => command.command.startsWith("/wstyle use ")).flatMap(command => {
    const id=command.command.slice("/wstyle use ".length);
    return (token.selected ?? []).some(value => value.toLocaleLowerCase() === id.toLocaleLowerCase()) || !matches(id,command.summary) ? [] :
      [{id:`card:${command.id}`,kind:"command" as const,label:id,description:command.summary,value:id+" "}];
  });
  const skillOptions: CompletionOption[] = skills.filter(skill => !skill.shadowed && matches(skill.name, skill.description)).map(skill => ({
    id: `skill:${skill.key}`, kind: "skill", label: skill.name, description: skill.description, value: skill.name,
    disabled: skill.pinned || full, badge: translate(skill.pinned ? "已固定" : full ? "固定数量已满" : "必须使用"),
  }));
  if (token.kind === "skill") return skillOptions;
  const options: CompletionOption[] = [];
  if (matches("skill", "skills", translate("选择必须使用的 Skill"))) options.push({ id: "skills", kind: "skills", label: "/skill", description: translate("选择必须使用的 Skill"), value: "/skill " });
  options.push(...commands.filter(command => !/^\/skills?$/i.test(command.command) && matches(command.command, translate(command.summary), ...(command.aliases ?? []))).map(command => ({
    id: `command:${command.id}`, kind: "command" as const, label: command.command, description: translate(command.summary), value: command.command + " ", badge: desktopCommandAvailable(command.command) ? undefined : translate("终端参考"),
  })));
  if (query) options.push(...skillOptions);
  return options;
}
