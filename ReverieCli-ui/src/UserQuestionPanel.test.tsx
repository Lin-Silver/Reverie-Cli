// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { UserQuestionPanel, type UserInputRequest, type UserQuestionDraft } from "./UserQuestionPanel";

afterEach(cleanup);
const question: UserInputRequest = { question_id:"q1",question:"选择实现方式？",reason:"test",options:["A","B","C"],custom_answer:true,multiple:false,project_root:"project",session_id:"session",run_id:"run" };

it("waits for explicit selection and submission, and offers a fourth custom answer", async () => {
  const resolve = vi.fn().mockResolvedValue(undefined);
  render(<UserQuestionPanel question={question} resolve={resolve} />);
  expect((screen.getByRole("button",{name:"提交回答"}) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getAllByRole("radio")).toHaveLength(4);
  fireEvent.click(screen.getByLabelText("2. B"));
  expect(resolve).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button",{name:"提交回答"}));
  await waitFor(() => expect(resolve).toHaveBeenCalledWith("B",false));
});

it("preserves custom newlines, keeps failed answers for retry, and separates cancellation", async () => {
  const resolve = vi.fn().mockRejectedValueOnce(new Error("still pending")).mockResolvedValue(undefined);
  render(<UserQuestionPanel question={question} resolve={resolve} />);
  fireEvent.click(screen.getByLabelText("4. 自定义回答"));
  fireEvent.change(screen.getByRole("textbox"),{target:{value:"我的选项\nsecond line 😀"}});
  fireEvent.click(screen.getByRole("button",{name:"提交回答"}));
  await waitFor(() => expect(screen.getByRole("alert").textContent).toBe("still pending"));
  expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("我的选项\nsecond line 😀");
  expect(resolve).toHaveBeenCalledWith("我的选项\nsecond line 😀",false);
  fireEvent.click(screen.getByRole("button",{name:"取消询问"}));
  await waitFor(() => expect(resolve).toHaveBeenLastCalledWith(undefined,true));
});

it("uses multiselect only when explicitly requested", async () => {
  const resolve = vi.fn().mockResolvedValue(undefined);
  render(<UserQuestionPanel question={{...question,multiple:true}} resolve={resolve} />);
  fireEvent.click(screen.getByLabelText("3. C"));
  fireEvent.click(screen.getByLabelText("1. A"));
  fireEvent.click(screen.getByRole("button",{name:"提交回答"}));
  await waitFor(() => expect(resolve).toHaveBeenCalledWith("A\nC",false));
});

it("restores a question draft after navigating away and remounting", async () => {
  const drafts = new Map();
  const resolve = vi.fn().mockResolvedValue(undefined);
  const first = render(<UserQuestionPanel question={question} drafts={drafts} resolve={resolve} />);
  fireEvent.click(screen.getByLabelText("4. 自定义回答"));
  fireEvent.change(screen.getByRole("textbox"),{target:{value:"retained\n😀"}});
  first.unmount();
  render(<UserQuestionPanel question={question} drafts={drafts} resolve={resolve} />);
  expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("retained\n😀");
  fireEvent.click(screen.getByRole("button",{name:"提交回答"}));
  await waitFor(() => expect(drafts.has(question.question_id)).toBe(false));
  expect(resolve).toHaveBeenCalledWith("retained\n😀",false);
});

it("sends an original trusted option ID only after explicitly selecting and submitting it", async () => {
  const resolve=vi.fn().mockResolvedValue(undefined);
  const trusted={...question,option_ids:["accept-id","decline-id","cancel-id"]};
  render(<UserQuestionPanel question={trusted} resolve={resolve} drafts={new Map([["q1",{selected:[0],custom:false,text:""}]])}/>);
  expect((screen.getByRole('button',{name:'提交回答'}) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByLabelText('2. B'));
  expect(resolve).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole('button',{name:'提交回答'}));
  await waitFor(()=>expect(resolve).toHaveBeenCalledWith('B',false,'decline-id'));
});

it("never attaches a trusted option ID to matching custom text or cancellation in a different question", async () => {
  const resolve=vi.fn().mockResolvedValue(undefined);
  const custom = render(<UserQuestionPanel question={{...question,option_ids:['accept-id','decline-id','cancel-id']}} resolve={resolve}/>);
  fireEvent.click(screen.getByLabelText('1. A'));
  fireEvent.click(screen.getByLabelText('4. 自定义回答'));
  fireEvent.change(screen.getByRole('textbox'),{target:{value:'A'}});
  fireEvent.click(screen.getByRole('button',{name:'提交回答'}));
  await waitFor(()=>expect(resolve).toHaveBeenCalledWith('A',false));
  custom.unmount();
  render(<UserQuestionPanel question={{ ...question, question_id: "another", option_ids: ["accept-id", "decline-id", "cancel-id"] }} resolve={resolve} />);
  fireEvent.click(screen.getByRole('button',{name:'取消询问'}));
  await waitFor(()=>expect(resolve).toHaveBeenLastCalledWith(undefined,true));
});

it('shows the exact trusted confirmation details before allowing any answer',()=>{
  const reason='Exact proposal revision 7\nReview the preserved source and requested change.';
  render(<UserQuestionPanel question={{...question,reason,option_ids:['apply','decline','cancel']}} resolve={vi.fn()}/>);
  const details=screen.getByText('确认详情').closest('details')!;
  expect(details.open).toBe(true);expect(details.querySelector('pre')?.textContent).toBe(reason);
  expect((screen.getByRole('button',{name:'提交回答'}) as HTMLButtonElement).disabled).toBe(true);
});

it("blocks duplicate submit and cancellation after returning to a question whose answer is still in flight", async () => {
  const drafts = new Map<string, UserQuestionDraft>();
  let reportFailure!: (error: Error) => void;
  const pending = new Promise<void>((_, reject) => { reportFailure = reject; });
  const resolve = vi.fn().mockReturnValueOnce(pending).mockResolvedValue(undefined);
  const customQuestion = { ...question, options: [] };
  const first = render(<UserQuestionPanel question={customQuestion} drafts={drafts} resolve={resolve} />);
  const answerText = "Don't lose this draft\nSecond line";
  fireEvent.change(screen.getByRole("textbox"), { target: { value: answerText } });
  const submit = () => screen.getByRole("button", { name: /\u63d0\u4ea4/ }) as HTMLButtonElement;
  const cancel = () => screen.getByRole("button", { name: "\u53d6\u6d88\u8be2\u95ee" }) as HTMLButtonElement;
  fireEvent.submit(screen.getByRole("form"));
  expect(resolve).toHaveBeenCalledOnce();
  first.unmount();

  render(<UserQuestionPanel question={customQuestion} drafts={drafts} resolve={resolve} />);
  const textbox = screen.getByRole("textbox") as HTMLTextAreaElement;
  expect(textbox.value).toBe(answerText);
  expect(textbox.disabled).toBe(true);
  expect(submit().disabled).toBe(true);
  expect(cancel().disabled).toBe(true);
  fireEvent.submit(screen.getByRole("form"));
  fireEvent.click(cancel());
  expect(resolve).toHaveBeenCalledOnce();

  await act(async () => { reportFailure(new Error("Question is still pending.")); });
  expect(screen.getByRole("alert").textContent).toBe("Question is still pending.");
  expect(textbox.value).toBe(answerText);
  expect(textbox.disabled).toBe(false);
  fireEvent.click(submit());
  await waitFor(() => expect(resolve).toHaveBeenCalledTimes(2));
  expect(resolve).toHaveBeenLastCalledWith(answerText, false);
  await waitFor(() => expect(drafts.has(question.question_id)).toBe(false));
});

it.each(["stay", "leave"] as const)("does not lose keyboard Cancel focus or steal moved focus across a failed question cancellation (%s)", async (intent) => {
  let reject!: (error: Error) => void;
  const firstAttempt = new Promise<void>((_resolve, fail) => { reject = fail; });
  const resolve = vi.fn().mockReturnValueOnce(firstAttempt).mockResolvedValue(undefined);
  const user = userEvent.setup();
  render(<>
    <UserQuestionPanel question={{ ...question, options: [] }} resolve={resolve} />
    <button type="button">Independent control</button>
  </>);
  const textbox = screen.getByRole("textbox", { name: "自定义回答" }) as HTMLTextAreaElement;
  const cancel = screen.getByRole("button", { name: "取消询问" }) as HTMLButtonElement;
  const external = screen.getByRole("button", { name: "Independent control" });
  await user.type(textbox, "Keep my draft");
  await user.tab();
  expect(document.activeElement).toBe(cancel);
  await user.keyboard("{Enter}");
  expect(cancel.disabled).toBe(false);
  expect(cancel.getAttribute("aria-disabled")).toBe("true");
  expect(document.activeElement).toBe(cancel);
  await user.keyboard("{Enter}[Space]");
  expect(resolve.mock.calls).toEqual([[undefined, true]]);

  if (intent === "leave") {
    await user.tab();
    expect(document.activeElement).toBe(external);
  }
  await act(async () => reject(new Error("Cancellation could not complete.")));
  expect((await screen.findByRole("alert")).textContent).toBe("Cancellation could not complete.");
  expect(textbox.value).toBe("Keep my draft");
  expect(cancel.getAttribute("aria-disabled")).toBeNull();
  expect(cancel.disabled).toBe(false);
  expect(document.activeElement).toBe(intent === "leave" ? external : cancel);
  if (intent === "stay") {
    await user.keyboard("{Enter}");
    expect(resolve.mock.calls).toEqual([[undefined, true], [undefined, true]]);
  }
});


it.each(["stay", "move"] as const)("ordinary keyboard Submit remains a deliberate retry after a failed reply (%s)", async intent => {
  let fail!: (error: Error)=>void;
  const pending = new Promise<void>((_resolve,reject)=>{ fail=reject; });
  const resolve = vi.fn().mockReturnValueOnce(pending).mockResolvedValue(undefined);
  const user = userEvent.setup();
  render(<>
    <UserQuestionPanel question={{...question, options: []}} resolve={resolve}/>
    <button type="button">Outside synthetic action</button>
  </>);
  const textbox = screen.getByRole("textbox") as HTMLTextAreaElement;
  const answer = "合成回答\nsecond line 😀";
  fireEvent.change(textbox,{target:{value:answer}});
  await user.tab();
  expect(document.activeElement).toBe(screen.getByRole("button",{name:"取消询问"}));
  await user.tab();
  const submit = screen.getByRole("button",{name:"提交回答"}) as HTMLButtonElement;
  expect(document.activeElement).toBe(submit);
  await user.keyboard("{Enter}");
  expect(resolve).toHaveBeenCalledExactlyOnceWith(answer,false);
  expect(submit.getAttribute("aria-busy")).toBe("true");
  expect(submit.getAttribute("aria-disabled")).toBe("true");
  expect(submit.disabled).toBe(false);
  expect(document.activeElement).toBe(submit);
  await user.keyboard("{Enter} ");
  fireEvent.click(submit);
  expect(resolve).toHaveBeenCalledTimes(1);

  const outside = screen.getByRole("button",{name:"Outside synthetic action"});
  if(intent==="move") await user.click(outside);
  await act(async()=>{fail(new Error("Owned synthetic reply failed"));});
  expect(screen.getByRole("alert").textContent).toBe("Owned synthetic reply failed");
  expect(textbox.value).toBe(answer);
  expect(textbox.disabled).toBe(false);
  expect(submit.disabled).toBe(false);
  expect(document.activeElement).toBe(intent==="move"?outside:submit);
  expect(resolve).toHaveBeenCalledTimes(1);
  if(intent==="stay") {
    await user.keyboard("{Enter}");
    expect(resolve).toHaveBeenCalledTimes(2);
    expect(resolve).toHaveBeenLastCalledWith(answer,false);
  }
});

it("shows cancellation instead of answer submission during an explicit cancel and an exact-owner remount", async () => {
  const drafts=new Map<string,UserQuestionDraft>();
  let reject!:(error:Error)=>void;
  const resolve=vi.fn().mockImplementation(()=>new Promise<void>((_done,fail)=>{reject=fail;}));
  const first=render(<UserQuestionPanel question={question} resolve={resolve} drafts={drafts}/>);
  fireEvent.click(screen.getByLabelText("2. B"));
  fireEvent.click(screen.getByRole("button",{name:"取消询问"}));
  expect(screen.getByRole("status").textContent).toBe("正在取消询问…");
  expect(screen.queryByRole("button",{name:"正在提交回答…"})).toBeNull();
  expect(resolve.mock.calls).toEqual([[undefined,true]]);
  first.unmount();
  render(<UserQuestionPanel question={{...question}} resolve={resolve} drafts={drafts}/>);
  expect(screen.getByRole("status").textContent).toBe("正在取消询问…");
  expect((screen.getByRole("button",{name:"提交回答"}) as HTMLButtonElement).disabled).toBe(true);
  expect(resolve.mock.calls).toEqual([[undefined,true]]);
  await act(async()=>reject(new Error("Fixture cancellation offline")));
  expect(screen.getByRole("alert").textContent).toBe("Fixture cancellation offline");
  expect(screen.queryByRole("status")).toBeNull();
});

it("does not infer a cancellation or answer label from a pending draft for another project", async () => {
  const drafts=new Map<string,UserQuestionDraft>();
  let done!:()=>void;
  const resolve=vi.fn().mockImplementation(()=>new Promise<void>(yes=>{done=yes;}));
  const first=render(<UserQuestionPanel question={question} resolve={resolve} drafts={drafts}/>);
  fireEvent.click(screen.getByRole("button",{name:"取消询问"}));
  first.unmount();
  render(<UserQuestionPanel question={{...question,project_root:"other project"}} resolve={resolve} drafts={drafts}/>);
  expect(screen.getByRole("status").textContent).toBe("正在处理询问…");
  expect(screen.queryByRole("button",{name:"正在提交回答…"})).toBeNull();
  expect(screen.queryByText("正在取消询问…")).toBeNull();
  expect(resolve.mock.calls).toEqual([[undefined,true]]);
  await act(async()=>done());
});

it("keeps the ordinary answer-pending label until its explicit answer succeeds", async () => {
  let done!:()=>void;
  const resolve=vi.fn().mockImplementation(()=>new Promise<void>(yes=>{done=yes;}));
  render(<UserQuestionPanel question={question} resolve={resolve}/>);
  fireEvent.click(screen.getByLabelText("2. B"));
  fireEvent.click(screen.getByRole("button",{name:"提交回答"}));
  expect(screen.getByRole("button",{name:"正在提交回答…"})).toBeTruthy();
  expect(screen.queryByText("正在取消询问…")).toBeNull();
  await act(async()=>done());
  expect(screen.queryByRole("button",{name:"正在提交回答…"})).toBeNull();
  expect(resolve.mock.calls).toEqual([["B",false]]);
});
