// @vitest-environment jsdom
import { cleanup, render, screen, within } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { RichAnswer } from './RichAnswer';
import { parseAnswerBlock } from './answer-blocks';

afterEach(cleanup);

const href='https://example.invalid/internal-path?fixture=marker#section';

it('uses the hostname as visible text for a valid unlabeled source without shortening its destination',()=>{
  render(<RichAnswer block={{type:'sources',items:[{label:'',url:href}]}}/>);
  const link=screen.getByRole('link',{name:'example.invalid'});
  expect(link.textContent).toBe('example.invalid');
  expect(link.getAttribute('href')).toBe(href);
  expect(link.textContent).not.toMatch(/internal-path|fixture|section/);
});

it('names blank links and sources inside a card while preserving explicitly written labels',()=>{
  render(<RichAnswer block={{type:'cards',items:[{title:'Fixture card',description:'Fixture description',
    sources:[{label:' ',url:'https://sources.invalid/reference'}],
    links:[{label:' \t\n ',url:href},{label:'Original label',url:'https://named.invalid/'}],
  }]}}/>);
  const article=screen.getByRole('article');
  expect(within(article).getByRole('heading',{name:'Fixture card'})).toBeTruthy();
  expect(within(article).getByRole('link',{name:'sources.invalid'})).toBeTruthy();
  expect(within(article).getByRole('link',{name:'example.invalid'}).getAttribute('href')).toBe(href);
  expect(within(article).getByRole('link',{name:'Original label'})).toBeTruthy();
});

it('keeps a nonblank label literal rather than replacing or trimming it',()=>{
  const label='  Original <reference>  ';
  const {container}=render(<RichAnswer block={{type:'sources',items:[{label,url:href}]}}/>);
  const link=screen.getByRole('link',{name:'Original <reference>'});
  expect(link.querySelector('span')?.textContent).toBe(label);
  expect(container.querySelector('reference')).toBeNull();
});

it('does not expose invalid or credentialed destinations as links or hostname fallback text',()=>{
  const {container}=render(<RichAnswer block={{type:'sources',items:[
    {label:'',url:'https://fixture:placeholder@example.invalid/'},
    {label:' ',url:'file:///fixture/private'},
    {label:'Rejected target',url:'javascript:alert(0)'},
  ]}}/>);
  expect(screen.queryByRole('link')).toBeNull();
  expect(screen.getByText('Rejected target').tagName).toBe('SPAN');
  expect(container.textContent).not.toMatch(/example\.invalid|placeholder|private/);
});

it('does not recover missing labels or unexpected fields from a malformed answer block',()=>{
  expect(parseAnswerBlock(JSON.stringify({type:'sources',items:[{url:href}]}))).toBeNull();
  expect(parseAnswerBlock(JSON.stringify({type:'sources',items:[{url:href,label:'',unexpected:true}]}))).toBeNull();
});