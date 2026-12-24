// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { I18nProvider } from './i18n';
import { SkillCatalogueDiagnostics } from './SkillCatalogueDiagnostics';
import { skillCatalogueDiagnostics } from './skill-catalogue-diagnostics';

afterEach(cleanup);

const fixture={name:'Fixture invalid skill',scope:'Workspace',root:'Synthetic source root',path:'C:/synthetic/private/SKILL.md',
  message:'Skill frontmatter is missing its closing --- delimiter.'};

it('folds returned safe names, sources and known reasons into an inert diagnostic disclosure',()=>{
  const {container}=render(<I18nProvider language="en-US"><SkillCatalogueDiagnostics issues={[fixture]}/></I18nProvider>);
  const details=container.querySelector('details')!;
  expect(details.open).toBe(false);
  expect(screen.getByText('Skill discovery issues').tagName).toBe('SUMMARY');
  expect(details.textContent).toContain(fixture.name);
  expect(details.textContent).toContain('Workspace');
  expect(details.textContent).toContain('The skill header is missing its closing --- line.');
  for(const hidden of [fixture.path,fixture.root,fixture.message])expect(details.textContent).not.toContain(hidden);
  expect(details.querySelector('a, button, img')).toBeNull();
});

it('does not render raw paths, raw errors or unknown scopes',()=>{
  const entry={...fixture,name:'C:/synthetic/private',scope:'C:/synthetic/private',message:'Opaque failure at C:/synthetic/private with fixture-only content'};
  const {container}=render(<I18nProvider language="en-US"><SkillCatalogueDiagnostics issues={[entry]}/></I18nProvider>);
  expect(container.textContent).toContain('Unnamed skill');
  expect(container.textContent).toContain('Source not identified');
  expect(container.textContent).toContain('No short reason is available.');
  expect(container.textContent).not.toContain('C:/synthetic/private');
  expect(container.textContent).not.toContain('fixture-only content');
});

it('keeps extension fallback a localized read-only diagnostic without copying root or raw text',()=>{
  const extension={...fixture,name:'Extensions',scope:'Plugin',root:'.reverie/extensions/installations'};
  const {container}=render(<I18nProvider language="zh-CN"><SkillCatalogueDiagnostics issues={[extension]}/></I18nProvider>);
  expect(container.textContent).toContain('无法核验插件技能目录。');
  expect(container.textContent).not.toContain(extension.root);
  expect(container.textContent).not.toContain(extension.message);
});

it('caps output size and does not invent diagnostics for missing receipts',()=>{
  const result=skillCatalogueDiagnostics(Array.from({length:30},()=>({...fixture,name:'🧪'.repeat(90)})));
  expect(result.rows).toHaveLength(12);
  expect(result.truncated).toBe(true);
  expect(Array.from(result.rows[0].name!)).toHaveLength(64);
  expect(skillCatalogueDiagnostics(null)).toEqual({rows:[],truncated:false});
});