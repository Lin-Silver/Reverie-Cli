import type {JsonRecord} from './core-actions';

// Retain presentation state that may arrive before the renderer loads. Never replay actions or approvals.
export class PluginStartupEvents {
  private readonly projects=new Map<string,{id:string;done:boolean;messages:Map<string,JsonRecord>}>();
  clear(){this.projects.clear();}
  record(message:JsonRecord){
    const event=message.type==='prompt.event'?message.event as JsonRecord|undefined:undefined;
    if(!event||event.automatic!==true||typeof event.project_root!=='string')return;
    const root=event.project_root;
    if(event.type==='extension.progress'&&event.phase==='started'&&typeof event.operation_id==='string'&&event.operation_id){
      const previous=this.projects.get(root);
      if(previous?.id===event.operation_id)return;
      this.projects.set(root,{id:event.operation_id,done:false,messages:new Map([['started',message]])});return;
    }
    const current=this.projects.get(root);if(!current||current.done)return;
    if(event.type==='plugin.startup_check'){
      const result=event.result as JsonRecord|undefined;
      if(!result||(result.type!=='error'&&result.operation_id!==current.id))return;
      current.done=true;current.messages.set('result',message);
    }else if(event.operation_id===current.id){
      if(event.type==='plugin.update_check'&&typeof event.plugin_id==='string')current.messages.set('check:'+event.plugin_id,message);
      else if(event.type==='extension.progress')current.messages.set('phase',message);
    }
  }
  forProject(root:string):JsonRecord[]{return [...(this.projects.get(root)?.messages.values()||[])];}
}
