import { describe, expect, it } from 'vitest';
import { formatSessionListTime } from './session-list-time';
const now = new Date(2026,11,21,12,0,0);
const local = (year:number,month:number,day:number,hour=9,minute=5)=>new Date(year,month-1,day,hour,minute);
describe('ordinary session list timestamp',()=>{
  for (const language of ['en-US','zh-CN']) {
    it(language+' keeps the current local day display',()=>{
      expect(formatSessionListTime('2026-12-21T09:05:00.123456',language,now)).toBe(local(2026,12,21).toLocaleTimeString(language,{hour:'2-digit',minute:'2-digit'}));
    });
    it(language+' keeps month/day for another day in the same year',()=>{
      expect(formatSessionListTime('2026-11-20T09:05:00',language,now)).toBe(local(2026,11,20).toLocaleDateString(language,{month:'short',day:'numeric'}));
    });
    it(language+' disambiguates an older conversation on the same calendar date',()=>{
      expect(formatSessionListTime('2025-12-21T09:05:00.000001',language,now)).toBe(local(2025,12,21).toLocaleDateString(language,{year:'numeric',month:'short',day:'numeric'}));
      expect(formatSessionListTime('2025-11-20T09:05:00',language,now)).not.toBe(formatSessionListTime('2026-11-20T09:05:00',language,now));
    });
    it(language+' retains an explicit offset using the displayed local year',()=>{
      const value='2026-01-01T00:15:00+14:00';
      const date=new Date(value);
      expect(formatSessionListTime(value,language,now)).toBe(date.toLocaleDateString(language,{...(date.getFullYear()!==now.getFullYear()?{year:'numeric'}:{}),month:'short',day:'numeric'}));
    });
    it(language+' accepts a legacy leap day without an explicit timezone',()=>{
      const date=local(2024,2,29);
      expect(formatSessionListTime('2024-02-29T09:05:00.12',language,now)).toBe(date.toLocaleDateString(language,{year:'numeric',month:'short',day:'numeric'}));
    });
  }
  it.each([null,undefined,'','   ',0,{},'yesterday','2025-02-29T09:05:00','2026-04-31T12:00:00Z','2026-12-21T24:00:00','2026-12-21T08:60:00','2026-12-21T00:00:00+25:00','2026-12-21'])('does not label missing or malformed timestamps as actual dates (%j)',value=>{
    expect(formatSessionListTime(value,'en-US',now)).toBeNull();
  });
});