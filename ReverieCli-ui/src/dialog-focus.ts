import {useEffect, useRef} from 'react';
import {focusableElements} from './focusable-elements';

export function useDialogFocus(dialogRef:{current:HTMLElement|null},close?:()=>void):void {
  const closeRef=useRef(close);closeRef.current=close;
  const restoreFocus=useRef<HTMLElement|null>(typeof document!=='undefined'&&document.activeElement instanceof HTMLElement?document.activeElement:null);
  useEffect(()=>{
    const dialog=dialogRef.current;if(!dialog)return;
    const focusable=()=>focusableElements(dialog);
    const initial=focusable().find(element=>element.hasAttribute('autofocus'))??focusable()[0]??dialog;initial.focus();
    const keyDown=(event:globalThis.KeyboardEvent)=>{
      if(event.isComposing||event.keyCode===229)return;
      if(event.key==='Escape'&&closeRef.current){event.preventDefault();event.stopPropagation();closeRef.current();return;}
      if(event.key!=='Tab')return;
      const elements=focusable();
      if(!elements.length){event.preventDefault();dialog.focus();return;}
      const first=elements[0],last=elements[elements.length-1];
      if(event.shiftKey&&(document.activeElement===first||!elements.includes(document.activeElement as HTMLElement))){event.preventDefault();last.focus();}
      else if(!event.shiftKey&&(document.activeElement===last||!elements.includes(document.activeElement as HTMLElement))){event.preventDefault();first.focus();}
    };
    dialog.addEventListener('keydown',keyDown);
    return()=>{dialog.removeEventListener('keydown',keyDown);restoreFocus.current?.focus();};
  },[dialogRef]);
}
