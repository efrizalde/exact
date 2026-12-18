function $day(then,now,offset,mode){
  const a=Math.trunc(then)+offset*60000,b=Math.trunc(now)+offset*60000;
  if(!(Math.abs(offset)<=1080&&Math.min(a,b)>=-62135596800000&&Math.max(a,b)<=253402300799999))return '';
  const day=Math.floor(a/86400000),today=Math.floor(b/86400000),apart=day-today;
  const relative=['Yesterday','Today','Tomorrow'][apart+1];
  const list=mode==='list';
  if(mode==='day-time'||list&&!apart){
    const time=$time(Math.floor(a-day*86400000),0,'short');
    return list?time:(relative||$date(then,offset,'medium'))+' at '+time;
  }
  if(relative&&(!list||apart<0))return relative;
  if(mode==='day')return $date(then,offset,'medium');
  const d=new Date(day*86400000),year=d.getUTCFullYear();
  const weekday=['Sunday','Monday','Tuesday','Wednesday','Thursday','Friday','Saturday'][d.getUTCDay()];
  if(Math.abs(apart)<=6&&(!list||apart<0))return weekday;
  if(list)return (d.getUTCMonth()+1)+'/'+d.getUTCDate()+'/'+String(year%100).padStart(2,'0');
  const style=year===new Date(today*86400000).getUTCFullYear()?'month-day':'medium';
  return weekday.slice(0,3)+', '+$date(then,offset,style);
}
