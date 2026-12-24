/** @vitest-environment jsdom */
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { AnswerMarkdown } from "./AnswerMarkdown";

afterEach(cleanup);
const table = (value: string) => "| 名称 | 说明 |\n| --- | --- |\n| 条目 | " + value + " |";
const show = (s: string) => render(<AnswerMarkdown>{s}</AnswerMarkdown>);
const lastCell = () => screen.getAllByRole("cell").at(-1)!;

it.each(["<br>","<br/>","<br />","<BR />"])("renders a plain %s in an ordinary table as a reading line break", marker=>{
  show(table("第一行"+marker+"第二行"));
  const cell=lastCell(), br=cell.querySelector("br");
  expect(br).not.toBeNull();
  expect(br?.previousSibling?.textContent).toBe("第一行");
  const nodes=Array.from(cell.childNodes), at=nodes.indexOf(br!);
  expect(nodes.slice(at+1).map(n=>n.textContent).join("")).toMatch(/^\s*第二行$/);
  expect(cell.innerHTML).not.toContain("&lt;");
});

it("handles headers and breaks inside emphasis, preserving the enclosing text formatting",()=>{
  show("| Part<br>name | Notes |\n| --- | --- |\n| A | **说明<br/>下一段** |");
  expect(screen.getAllByRole("columnheader")[0].querySelectorAll("br")).toHaveLength(1);
  const emphasis=lastCell().querySelector("strong")!;
  expect(emphasis.querySelectorAll("br")).toHaveLength(1);
  expect(emphasis.textContent?.replace(/\s/g,"")).toBe("说明下一段");
});

it("does not interpret literals, escaped markers, attributes, other tags or paragraph HTML",()=>{
  const md=table("`<br>` / \\<br> / &lt;br&gt; / <br title=\"note\"> / <b>text</b>") + "\n\nparagraph<br>end";
  show(md);const cell=lastCell();
  expect(cell.querySelector("code")?.textContent).toBe("<br>");
  expect(cell.querySelectorAll("br,b,[title]")).toHaveLength(0);
  expect(cell.textContent).toContain('<br title="note">');
  expect(cell.textContent).toContain("<b>text</b>");
  expect(cell.textContent?.match(/<br>/g)).toHaveLength(3);
  expect(screen.getByText("paragraph<br>end").querySelector("br")).toBeNull();
});

it("keeps source-overflow evidence literal, with no new controls or links",()=>{
  const md="| A | B |\n| --- | --- |\n| x | alpha<br>beta | extra<br>value |";
  const {container}=show(md);
  expect(within(screen.getByRole("table")).getAllByRole("cell")[1].querySelector("br")).not.toBeNull();
  const preserved=container.querySelector("pre")!;
  expect(preserved.textContent).toBe("| x | alpha<br>beta | extra<br>value |");
  expect(preserved.querySelector("br")).toBeNull();
  expect(container.querySelector("a,button")).toBeNull();
});
