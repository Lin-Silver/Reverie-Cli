// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { AnswerMarkdown } from './AnswerMarkdown';
import { I18nProvider } from './i18n';

afterEach(cleanup);

function labelFor(box:HTMLElement):HTMLElement {
  const id=box.getAttribute('aria-labelledby');
  expect(id).toBeTruthy();
  const label=document.getElementById(id!);
  expect(label?.tagName).toBe('SPAN');
  return label!;
}

it('uses the task body as the accessible name of an inert tight-list checkbox',()=>{
  const {container}=render(<AnswerMarkdown>{'- [ ] Read **the code**'}</AnswerMarkdown>);
  const box=screen.getByRole('checkbox',{name:'Read the code'}) as HTMLInputElement;
  const label=labelFor(box);
  expect(label.parentElement).toBe(box.parentElement);
  expect(label.querySelector('strong')?.textContent).toBe('the code');
  expect(container.textContent?.match(/Read the code/g)).toHaveLength(1);
  expect(box.checked).toBe(false);
  expect(box.disabled).toBe(true);
});

it('associates only the first paragraph of a loose task with its checked indicator',()=>{
  render(<AnswerMarkdown>{'- [x] Already reviewed\n\n  Further details\n\n- [ ] Next'}</AnswerMarkdown>);
  const box=screen.getByRole('checkbox',{name:'Already reviewed'}) as HTMLInputElement;
  expect(labelFor(box).parentElement?.tagName).toBe('P');
  expect(box.checked&&box.disabled).toBe(true);
  expect(screen.getByText('Further details')).toBeTruthy();
});

it('does not mix labels of nested items or reuse their ids between replies',()=>{
  const content='- [ ] Parent action\n  - [x] Child action';
  render(<><AnswerMarkdown>{content}</AnswerMarkdown><AnswerMarkdown streaming>{content}</AnswerMarkdown></>);
  const parents=screen.getAllByRole('checkbox',{name:'Parent action'});
  const children=screen.getAllByRole('checkbox',{name:'Child action'});
  expect(parents).toHaveLength(2);
  expect(children).toHaveLength(2);
  expect(new Set([...parents,...children].map(box=>labelFor(box).id)).size).toBe(4);
  for(const parent of parents)expect(labelFor(parent).textContent).not.toContain('Child action');
});

it('uses a localized neutral name when no direct text is available',()=>{
  render(<I18nProvider language="en-US"><AnswerMarkdown>{'- [ ] ![Fixture image](../image.png)'}</AnswerMarkdown></I18nProvider>);
  const box=screen.getByRole('checkbox',{name:'Checklist item'});
  expect(box.getAttribute('aria-labelledby')).toBeNull();
  expect(box).toHaveProperty('disabled',true);
  expect(screen.getByRole('img',{name:'Fixture image'})).toBeTruthy();
});

it('keeps the existing link inside its own label and raw HTML inert',()=>{
  const {container}=render(<AnswerMarkdown>{'- [ ] Read [Reference](https://example.invalid/reference) <input type="checkbox" disabled>'}</AnswerMarkdown>);
  const box=screen.getByRole('checkbox',{name:'Read Reference'});
  const link=screen.getByRole('link',{name:'Reference'});
  expect(labelFor(box).contains(link)).toBe(true);
  expect(link.getAttribute('href')).toBe('https://example.invalid/reference');
  expect(container.querySelectorAll('input')).toHaveLength(1);
});