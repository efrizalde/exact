const $numbers=new WeakMap();
function $parsed(row,index){const input=row[index],values=$numbers.get(row),old=values?.get(index);if(old&&old[0]===input)return old[1];const value=$num(input);$numbers.set(row,(values||new Map()).set(index,[input,value]));return value;}
