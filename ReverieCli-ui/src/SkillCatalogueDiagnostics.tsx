import {useI18n} from './i18n';
import {skillCatalogueDiagnostics} from './skill-catalogue-diagnostics';

const words = {
  "en-US": {
    title: "Skill discovery issues",
    unknownName: "Unnamed skill",
    unknownScope: "Source not identified",
    limited: "Showing only the first reported issues.",
    scopes: { "Built-in": "Built-in", User: "User", App: "App", Workspace: "Workspace", Plugin: "Plugin" },
    reasons: {
      root: "The skill source is not a directory.",
      metadataShape: "The skill header must use key-value entries.",
      metadataEnd: "The skill header is missing its closing --- line.",
      fileScope: "The skill file is outside its registered source.",
      packageDirectory: "The skill package has no directory.",
      policyScope: "The skill policy is outside its package.",
      archiveRegistration: "The bundled skill archive no longer matches its registered contents.",
      archiveEmpty: "The archive contains no registered SKILL.md package.",
      extensionCatalogue: "The extension skill catalogue could not be verified.",
      unknown: "No short reason is available.",
    },
  },
  "zh-CN": {
    title: "技能发现问题",
    unknownName: "未命名技能",
    unknownScope: "来源未识别",
    limited: "仅显示最前面的部分问题。",
    scopes: { "Built-in": "内置", User: "用户", App: "应用", Workspace: "工作区", Plugin: "插件" },
    reasons: {
      root: "技能来源不是目录。",
      metadataShape: "技能头部必须使用键值对。",
      metadataEnd: "技能头部缺少收尾的 --- 分隔行。",
      fileScope: "技能文件位于登记来源之外。",
      packageDirectory: "技能包缺少目录。",
      policyScope: "技能策略文件位于技能包之外。",
      archiveRegistration: "内置技能压缩包与登记内容不一致。",
      archiveEmpty: "压缩包中没有登记的 SKILL.md 技能包。",
      extensionCatalogue: "无法核验插件技能目录。",
      unknown: "没有可显示的简短原因。",
    },
  },
} as const;

/** Collapsed, text-only diagnostics for records already present in the Skills receipt. */
export function SkillCatalogueDiagnostics({issues}:{issues:unknown}) {
  const {language} = useI18n();
  const labels = words[language];
  const {rows,truncated} = skillCatalogueDiagnostics(issues);
  if (!rows.length) return null;
  return <details className="skill-catalogue-diagnostics">
    <summary>{labels.title}</summary>
    <ul>{rows.map((row,index)=><li key={index}>
      <strong>{row.name ?? labels.unknownName}</strong>{" · "}{row.scope ? labels.scopes[row.scope] : labels.unknownScope}
      <p>{labels.reasons[row.reason]}</p>
    </li>)}</ul>
    {truncated && <p>{labels.limited}</p>}
  </details>;
}