import {useLayoutEffect, useRef} from 'react';
import {focusableElements} from './focusable-elements';

type DialogLayer={dialog:HTMLElement;backdrop:HTMLElement;zIndex:string;inert:boolean;restore:HTMLElement|null};
const dialogLayers=new WeakMap<Document,DialogLayer[]>();

function focusDialog(dialog:HTMLElement):void {
  const focusable=focusableElements(dialog);
  const initial=focusable.find(element=>element.hasAttribute('autofocus'))??focusable[0]??dialog;
  initial.focus();
}

function updateDialogLayers(layers:DialogLayer[]):void {
  const top=layers.at(-1);if(!top)return;
  for(const layer of layers){
    layer.backdrop.toggleAttribute('inert',layer.inert||layer!==top);
    layer.backdrop.style.zIndex=layer.zIndex;
  }
  if(layers.length<2)return;
  const maxZ=Math.max(...layers.map(layer=>Number(layer.dialog.ownerDocument.defaultView?.getComputedStyle(layer.backdrop).zIndex)||0));
  top.backdrop.style.zIndex=String(maxZ+1);
}

// Pass a backdrop only for dialogs that intentionally share an overlapping stack.
export function useDialogFocus(dialogRef:{current:HTMLElement|null},close?:()=>void,stackedBackdrop?:{current:HTMLElement|null}):void {
  const closeRef=useRef(close);closeRef.current=close;
  const restoreFocus=useRef<HTMLElement|null>(typeof document!=='undefined'&&document.activeElement instanceof HTMLElement?document.activeElement:null);
  useLayoutEffect(()=>{
    const dialog=dialogRef.current;if(!dialog)return;
    const backdrop=stackedBackdrop?.current;
    const layer=backdrop?{dialog,backdrop,zIndex:backdrop.style.zIndex,inert:backdrop.hasAttribute('inert'),restore:restoreFocus.current}:null;
    const owner=dialog.ownerDocument;
    const layers=layer?(dialogLayers.get(owner)??[]):null;
    if(layer&&layers){layers.push(layer);dialogLayers.set(owner,layers);updateDialogLayers(layers);}
    const focusable=()=>focusableElements(dialog);
    focusDialog(dialog);
    const keyDown=(event:globalThis.KeyboardEvent)=>{
      if(event.isComposing||event.keyCode===229||(layers&&layers.at(-1)!==layer))return;
      if(event.key==='Escape'&&closeRef.current){event.preventDefault();event.stopPropagation();closeRef.current();return;}
      if(event.key!=='Tab')return;
      const elements=focusable();
      if(!elements.length){event.preventDefault();dialog.focus();return;}
      const first=elements[0],last=elements[elements.length-1];
      if(event.shiftKey&&(document.activeElement===first||!elements.includes(document.activeElement as HTMLElement))){event.preventDefault();last.focus();}
      else if(!event.shiftKey&&(document.activeElement===last||!elements.includes(document.activeElement as HTMLElement))){event.preventDefault();first.focus();}
    };
    dialog.addEventListener('keydown',keyDown);
    return()=>{
      dialog.removeEventListener('keydown',keyDown);
      if(!layer||!layers){
        const active=owner.activeElement,restore=restoreFocus.current;
        // A destination or a newer modal may already own focus in this commit.
        // Restore the original trigger only when this closing dialog still owns it.
        if(restore?.isConnected&&(!active||active===owner.body||dialog.contains(active)))restore.focus();
        return;
      }
      const wasTop=layers.at(-1)===layer;
      const i=layers.indexOf(layer);if(i<0)return;
      layers.splice(i,1);
      for(const remaining of layers)if(layer.dialog.contains(remaining.restore))remaining.restore=layer.restore;
      layer.backdrop.toggleAttribute('inert',layer.inert);
      layer.backdrop.style.zIndex=layer.zIndex;
      updateDialogLayers(layers);
      if(layers.length===0)dialogLayers.delete(owner);
      const active=owner.activeElement;
      if(!wasTop||(active&&active!==owner.body&&!dialog.contains(active)))return;
      const next=layers.at(-1)?.dialog,restore=layer.restore;
      if(restore?.isConnected&&(!next||next.contains(restore)))restore.focus();
      else if(next)focusDialog(next);
    };
  },[dialogRef,stackedBackdrop]);
}
