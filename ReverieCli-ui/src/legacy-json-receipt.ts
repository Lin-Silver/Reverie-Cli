/** A native parser reason, not an archive version or a field-by-field diagnosis. */
export function incompleteLegacyJsonNotice(value:unknown,language:string):string|null {
  if(value===null||typeof value!=='object'||Array.isArray(value))return null;
  const report=value as Record<string,unknown>;
  if(report.present!==true||report.ownership!=='unreadable'||report.schema_version!==null||report.revision!==null
    ||!Array.isArray(report.issues)||report.issues.length!==1
    ||report.issues[0]!=='Legacy JSON record is incomplete; no migration defaults were guessed.')return null;
  return language==='en-US'
    ?'A legacy JSON record is missing a required field. The importer does not fill in missing fields.'
    :'旧版 JSON 中有记录缺少必填字段；导入程序不会代为补全。';
}
