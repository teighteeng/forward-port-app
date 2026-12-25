import {notice,hint,isOpen,isAnyone,needsLook} from './data.mjs';import {groups} from './popover.mjs';
const CW=9,CH=19,PAD=14;
export const pals={
 dark:{bg:'#16181D',fg:'#C9CCD3',bold:'#FFFFFF',line:'#7C828D',red:'#F2777A',green:'#8CC98C',yellow:'#E6C36A',cyan:'#6CC4CF'},
 light:{bg:'#FFFFFF',fg:'#2B2D31',bold:'#000000',line:'#82878F',red:'#B3261E',green:'#1F6F2E',yellow:'#7A5A00',cyan:'#006C7A'},
 mono:{bg:'#16181D',fg:'#C9CCD3',bold:'#C9CCD3',line:'#C9CCD3',red:'#C9CCD3',green:'#C9CCD3',yellow:'#C9CCD3',cyan:'#C9CCD3'}};
class Grid{constructor(w,h){this.w=w;this.h=h;this.c=Array.from({length:h},()=>Array.from({length:w},()=>({ch:' ',f:'fg',b:false,r:false})))}
 put(r,x,s,f='fg',o={}){[...String(s)].forEach((ch,i)=>{if(r<0||r>=this.h||x+i<0||x+i>=this.w)throw Error(`off grid r${r} c${x+i}: "${s}"`);if(ch.charCodeAt(0)>126&&!'─│┌┐└┘├┤'.includes(ch))throw Error('glyph '+ch);this.c[r][x+i]={ch,f,b:!!o.b,r:!!o.r}});return x+[...String(s)].length}
 rev(r,x,n){for(let i=x;i<x+n;i++)Object.assign(this.c[r][i],{r:true,f:'fg'})}
 html(p){const e=c=>c==' '?'&#160;':c=='&'?'&amp;':c=='<'?'&lt;':c;
  return this.c.map(row=>{let out='',i=0;while(i<row.length){let j=i,a=row[i],t='';while(j<row.length&&row[j].f==a.f&&row[j].b==a.b&&row[j].r==a.r)t+=e(row[j++].ch);
   const col=a.r?p.bg:a.b&&a.f=='fg'?p.bold:p[a.f];
   out+=`<span style="display: inline-block; vertical-align: top; width: ${(j-i)*CW}px; color: ${col}${a.r?`; background: ${p.fg}`:''}${a.b?'; font-weight: 700':''}">${t}</span>`;i=j}
   return `<div style="height: ${CH}px; white-space: nowrap">${out}</div>`}).join('\n')}
 text(){return this.c.map(r=>r.map(c=>c.ch).join('')).join('\n')}}
const cut=(s,n)=>{s=String(s);return s.length<=n?s:n<8?s.slice(0,n-1)+'~':s.slice(0,Math.ceil((n-1)/2))+'~'+s.slice(-Math.floor((n-1)/2))};
const end=(s,n)=>{s=String(s);return n<1?'':s.length<=n?s:s.slice(0,n-1)+'~'};
const pr=(s,n)=>String(s).padStart(n);
export const wrap=(s,n)=>{const out=[];let l='';for(let w of s.split(' ')){while(w.length>n){if(l){out.push(l);l=''}out.push(w.slice(0,n));w=w.slice(n)}if(l&&(l+' '+w).length>n){out.push(l);l=w}else l=l?l+' '+w:w}if(l)out.push(l);return out};
export const make=(w,h=24)=>new Grid(w,h);
function box(g,x,w,h,title,on){const l=on?'cyan':'line';g.put(0,x,'┌'+'─'.repeat(w-2)+'┐',l);for(let r=1;r<h-1;r++){g.put(r,x,'│',l);g.put(r,x+w-1,'│',l)}g.put(h-1,x,'└'+'─'.repeat(w-2)+'┘',l);g.put(0,x+2,` ${cut(title,w-6)} `,'fg',{b:true})}
const sep=(g,r,x,w,l)=>g.put(r,x,'├'+'─'.repeat(w-2)+'┤',l);
const tc=n=>n==0?'0 tunnels':n==1?'1 tunnel':`${n} tunnels`;
const center=(g,r,x,w,ls,f)=>ls.forEach((l,i)=>g.put(r+i,x+Math.floor((w-l.length)/2),l,f));
// A block of text in the middle of a pane: title, sentence.
const block=(g,x,w,r0,r1,m)=>{const n=Math.min(w-6,46),a=wrap(m.title,n),b=wrap(m.text,n),h=a.length+1+b.length;let r=Math.max(r0,r0+Math.floor((r1-r0-h)/2));a.forEach(l=>g.put(r++,x+3,l,m.f??'fg',{b:true}));r++;b.forEach(l=>g.put(r++,x+3,l));if(r-1>r1)throw Error('block too tall: '+m.title)};
export function hosts(g,x,w,h,d,o={}){box(g,x,w,h,`${o.focus?'* ':''}Hosts ${o.count??d.connected.length+d.others.length}`,o.focus);const inn=w-2;let r=1;
 if(o.banner){for(const l of wrap(o.banner,inn-4))g.put(r++,x+3,l,'yellow');g.put(r-wrap(o.banner,inn-4).length,x+1,'!','yellow',{b:true});r++}
 if(o.query!==undefined){g.put(r,x+3,'/ ','cyan',{b:true});g.put(r,x+5,o.query+' ');g.rev(r,x+5+o.query.length,1);r+=2}
 if(o.msg){block(g,x,w,r,h-2,o.msg);return}
 const line=(q,conn)=>{if(r>=h-1)return;const [s,f]=q.s??(q.re?['retrying','fg']:q.login?[`${q.n} stopped`,'yellow']:q.lost?[`${q.n} stopped`,'red']:conn?[tc(q.n),q.n?'green':'fg']:q.down?['unreachable','red']:q.via||q.blocked?['not checked','fg']:['reachable','fg']);const nw=inn-3-s.length-1,me=q.name==o.cur;
  g.put(r,x+1,me?'>':' ','cyan',{b:true});if(q.mark)g.put(r,x+2,'!','yellow',{b:true});g.put(r,x+3,cut(q.name,nw),'fg',{b:me});g.put(r,x+w-2-s.length,s,f);if(o.focus&&me)g.rev(r,x+1,inn);r++};
 for(const [t,l] of groups(d.connected)){g.put(r++,x+2,t,'fg',{b:true});l.forEach(q=>line(q,true));r++}
 g.put(r++,x+2,'Other hosts','fg',{b:true});const room=h-1-r;d.others.slice(0,room).forEach(q=>line(q,false));if(d.others.length>room){const t=` ${d.others.length-room} more below `;g.put(h-1,x+w-2-t.length,t)}}
const ACC={server:['server only','green'],kept:['server only','green'],anyone:['! anyone','yellow'],unknown:['? unknown','yellow']},NO=['','fg'],REF=['! refused','red'],SHUT=['! closed','yellow'],LIS=['listening','green'];
const acc=t=>isOpen(t)?ACC[t.acc]:NO;
const STATE={listening:LIS,stopped:['no answer','yellow'],probing:['not open yet','fg'],held:SHUT,closed:SHUT,changed:SHUT,inuse:REF,low:REF,disabled:REF,reconnecting:['reconnecting','fg'],off:['not running','fg'],lost:['! stopped','red']};
// Where one column must do for both, "anyone" always wins.
const one=t=>isAnyone(t)?ACC[t.acc]:t.st=='reconnecting'?['retrying','fg']:t.st=='probing'?['not open','fg']:STATE[t.st];
const HS={connected:o=>[`connected, ${o.ms} ms`,'green'],connecting:()=>['connecting','fg'],unreachable:()=>['! unreachable','red'],reconnecting:()=>['reconnecting, try 3','fg'],lost:()=>['! disconnected','red'],login:()=>['! waiting for login','yellow'],needslogin:()=>['! needs login','yellow'],elsewhere:()=>['logging in','fg'],blocked:()=>['! blocked','red']};
export function detail(g,x,w,h,o,p={}){const {tab='server',sel=0,first=0,focus}=p,tiny=w<50,L=focus?'cyan':'line',inn=w-2;box(g,x,w,h,(p.back?'< ':'')+(p.msg&&focus&&!p.dlg?'* ':'')+o.name,!!focus);let r=1;
 const [st,sf]=HS[o.state??'connected'](o),stt=tiny?st.replace('connected, ',''):st;g.put(r,x+2,cut(o.user,inn-stt.length-4));g.put(r,x+w-2-stt.length,stt,sf);r++;
 if(p.banner){sep(g,r++,x,w,L);wrap(p.banner,inn-4).forEach((l,i)=>{if(!i)g.put(r,x+1,'!','yellow',{b:true});g.put(r++,x+3,l,'yellow')})}
 if(p.msg){sep(g,r++,x,w,L);block(g,x,w,r,h-2,p.msg);return}
 sep(g,r,x,w,L);const an=o.tunnels.filter(isAnyone).length,tt=` ${focus=='tunnels'?'* ':''}Tunnels ${o.tunnels.length}${p.short?', press t':''} `;g.put(r,x+2,tt,'fg',{b:true});if(p.short&&an)g.put(r,x+3+tt.length,` ! ${an} open to anyone `,'yellow',{b:true});r++;const sx=x+(tiny?22:22);
 if(p.short);else if(o.tunnels.length){g.put(r,x+3,'This machine');g.put(r,sx,'Server');g.put(r,x+w-2-(tiny?5:6),tiny?'State':'Tunnel');r++;
  o.tunnels.slice(0,3).forEach((t,i)=>{const l=t.dir=='L',me=focus=='tunnels'&&p.tsel===i,[s,f]=tiny?one(t):STATE[t.st];
   g.put(r,x+1,me?'>':' ','cyan',{b:true});g.put(r,x+3,end(l?t.mac:`${t.mac} ${t.proc}`,15));g.put(r,x+19,l?'->':'<-','cyan',{b:true});g.put(r,sx,t.srv);const ax=x+w-2-s.length;
   if(!tiny){const [a,af]=l?[t.proc,'fg']:acc(t);g.put(r,sx+6,end(a,ax-sx-7),af)}g.put(r,ax,s,f);if(me)g.rev(r,x+1,inn);r++;
   const n=notice(t,o.name,'this machine',o.user.split('@')[0]);if(n&&(!tiny||me||p.notes))wrap(n,inn-6).forEach(q=>g.put(r++,x+5,q))});
  sep(g,r,x,w,L);if(o.tunnels.length>3){const t=` ${o.tunnels.length-3} more, press t `;g.put(r,x+w-2-t.length,t)}r++;
 }else{g.put(r++,x+3,p.list||!(tab=='server'?o.server:o.mac).length?'None yet.':'None yet. Pick a port and press enter.'.slice(0,inn-3));sep(g,r++,x,w,L)}
 const vis0=o.mac.filter(q=>!q.sys),sys=o.mac.length-vis0.length,s=tab=='server',A=` 1 ${tiny?'Server':'Server ports'}${p.scanning||p.noCount?'':' '+o.server.length} `,B=` 2 This machine ${vis0.length} `;let c=x+2;const star=focus=='ports';if(star)g.put(r,x+1,'*','fg',{b:true});
 g.put(r,c,(s?'[':' ')+A+(s?']':' '),'fg',{b:s});c+=A.length+(tiny?2:3);g.put(r,c,(s?' ':'[')+B+(s?' ':']'),'fg',{b:!s});r++;
 if(p.query!==undefined){g.put(r,x+3,'/ ','cyan',{b:true});g.put(r,x+5,p.query+' ');g.rev(r,x+5+p.query.length,1);r++}
 if(p.list){sep(g,h-3,x,w,L);block(g,x,w,r,h-4,p.list);g.put(h-2,x+3,end(p.foot??'',inn-4));return}
 const ps=(s?o.server:vis0).filter(q=>p.query?`${q.port} ${q.proc}`.includes(p.query):true),room=h-3-r-(!s&&sys?1:0),vis=ps.slice(first,first+room);if(room<1)throw Error('no room for ports '+o.name);
 vis.forEach((q,i)=>{const me=focus=='ports'&&first+i==sel,any=['anyone','unknown','closed'].includes(q.access),t=q.access?(tiny?{server:'server only',anyone:'! anyone',probing:'not open',unknown:'? unknown',closed:'! closed'}[q.access]:q.access=='probing'?'checking, not open yet':`${{server:'server only',anyone:'! open to anyone',unknown:'? not confirmed',closed:'! closed'}[q.access]}, port ${q.srv}`):q.at??'',bw=Math.min(15,Math.max(9,w-41));
  g.put(r+i,x+1,me?'>':' ','cyan',{b:true});g.put(r+i,x+3,pr(q.port,5),'fg',{b:true});
  if(tiny)g.put(r+i,x+10,end(q.proc??'unknown',w-2-10-(t?t.length+1:0)));else{const nw=w-27-bw;g.put(r+i,x+10,end(q.proc??'unknown',Math.min(nw,w-2-t.length-11)));const bx=x+10+nw+1,b=cut(q.bind,bw);if(!t||bx+b.length<x+w-2-t.length)g.put(r+i,bx,b)}
  if(t)g.put(r+i,x+w-2-t.length,t,any?'yellow':q.access=='probing'?'fg':'green');if(me)g.rev(r+i,x+1,inn)});
 if(!s&&sys)g.put(r+vis.length,x+3,end(`v shows ${sys} system ports`,inn-4));
 const dr=h-3;sep(g,dr,x,w,L);const cnt=ps.length?` ${first+1}-${first+vis.length} of ${ps.length} `:' 0 ports ';g.put(dr,x+w-2-cnt.length,cnt);
 const q=ps[sel];if(p.foot)g.put(h-2,x+3,end(p.foot,inn-4));else if(focus=='tunnels'){const t=o.tunnels[p.tsel];g.put(h-2,x+3,end(`${t.proc}, ${flags(t)}`,inn-4))}else if(sel<0);else if(q)g.put(h-2,x+3,cut(q.proc?`${q.proc} on ${q.bind}:${q.port}`:`unknown program${hint[q.port]?`, ${q.port} is usually ${hint[q.port]}`:` on ${q.bind}`}`,inn-4));else g.put(h-2,x+3,s?'Nothing is listening on the server.':'Nothing is listening here.')}
const flags=t=>t.saved?['saved',t.auto&&'reconnects'].filter(Boolean).join(', '):'not saved';
export function tunnels(g,w,h,list,{sel=0,scope}={}){const wide=w>=76,tiny=w<50,inn=w-2;box(g,0,w,h,`* Tunnels, ${cut(scope??'all hosts',w-20)}`,true);const bad=needsLook;
 const secs=[['Needs a look',list.filter(t=>t.st!='off'&&bad(t))],['Active',list.filter(t=>t.st!='off'&&!bad(t))],['Saved, not running',list.filter(t=>t.st=='off')]].filter(q=>q[1].length),flat=secs.flatMap(q=>q[1]),cur=flat[sel];
 if(!cur){block(g,0,w,1,h-2,{title:'No tunnels yet',text:'Open a host, then forward one of its ports. Tunnels you save stay here after they stop.'});return}
 const n=notice(cur,cur.host,'this machine')??'',dl=[`${cut(cur.host,Math.max(12,inn-4))}`,`${cur.proc}, ${flags(cur)}`,...wrap(n,inn-4)].filter(Boolean).map(l=>end(l,inn-4)),dr=h-2-dl.length;let r=1,shown=0;
 g.put(r,3,'This machine');g.put(r,22,'Server');if(!tiny)g.put(r,wide?42:29,'Host');g.put(r,w-2-(wide?6:5),wide?'Tunnel':'State');r++;
 out:for(const [t,l] of secs){if(r>=dr-1)break;g.put(r++,2,`${t} ${l.length}`,'fg',{b:true});for(const q of l){if(r>=dr)break out;const L=q.dir=='L',me=q===cur,[s,f]=wide?STATE[q.st]:one(q);g.put(r,1,me?'>':' ','cyan',{b:true});g.put(r,3,end(L?q.mac:`${q.mac} ${q.proc}`,15));g.put(r,19,L?'->':'<-','cyan',{b:true});g.put(r,22,q.srv);
  if(wide){const [a,af]=L?[q.proc,'fg']:acc(q);g.put(r,28,end(a,13),af);g.put(r,42,cut(q.host,w-2-13-42))}else if(!tiny)g.put(r,29,cut(q.host,w-2-12-29));g.put(r,w-2-s.length,s,f);if(me)g.rev(r,1,inn);r++;shown++}}
 sep(g,dr,0,w,'cyan');if(shown<list.length){const t=` ${list.length-shown} more below `;g.put(dr,w-2-t.length,t)}dl.forEach((l,i)=>g.put(dr+1+i,3,l,'fg',{b:i==0}))}
// All keys and marks. `cols` lists of groups; what does not fit scrolls.
export function help(g,w,h,cols){box(g,0,w,h,'* Keys',true);const cw=Math.floor((w-4)/cols.length);let left=0;cols.forEach((gs,i)=>{let r=1;const x=3+i*cw;const put=f=>{if(r<h-1)f(r);else left++;r++};gs.forEach(([t,ks],j)=>{if(j)put(()=>{});put(r=>g.put(r,x,t,'fg',{b:true}));ks.forEach(([k,d])=>put(r=>{g.put(r,x,k,'cyan',{b:true});g.put(r,x+9,end(d,Math.min(cw-10,w-2-x-9)))}))})});if(left){const t=` ${left} more below `;g.put(h-1,w-2-t.length,t)}}
// Keys flow over as many rows as they need; the panes get the rest of the screen.
export function keyRows(ks,w){const rows=[[]];let x=1;for(const [k,t] of ks){const n=k.length+1+t.length;if(x>1&&x+n>w-1){rows.push([]);x=1}rows.at(-1).push([x,k,t]);x+=n+2}return rows}
export function drawKeys(g,rows){rows.forEach((row,i)=>row.forEach(([x,k,t])=>{x=g.put(g.h-rows.length+i,x,k,'cyan',{b:true});g.put(g.h-rows.length+i,x+1,t)}))}
// lines: string (wrapped), {b} bold, {raw} hard-wrapped, {field,value}, '' blank
export function dialog(g,{title,lines,ks,w,x,r,f='yellow'}){w=Math.min(w??64,g.w-2);x??=Math.floor((g.w-w)/2);const n=w-4,out=[];if(lines.at(-1)==='')lines=lines.slice(0,-1);for(const l of lines){if(l==='')out.push(['']);else if(typeof l=='string')wrap(l,n).forEach(q=>out.push([q]));else if(l.field!==undefined)out.push([l.field+' ',l]);else{const v=l.b??l.raw;(v.length<=n?[v]:wrap(v,n)).forEach(q=>out.push([q,l]))}}
 const kr=keyRows(ks,w-2),h=out.length+kr.length+3;r??=Math.max(1,Math.floor((g.h-2-h)/2));if(r+h>g.h)throw Error('dialog too tall '+title);
 for(let i=0;i<h;i++)g.put(r+i,x,i==0?'┌'+'─'.repeat(w-2)+'┐':i==h-1?'└'+'─'.repeat(w-2)+'┘':'│'+' '.repeat(w-2)+'│',f);g.put(r,x+2,` ${end(title,w-6)} `,f=='line'?'fg':f,{b:true});
 out.forEach(([t,o],i)=>{const e=g.put(r+1+i,x+2,t,o?.f??'fg',{b:!!o?.b});if(o?.field!==undefined){const W=o.w??Math.min(24,n-t.length);g.put(r+1+i,e,' '.repeat(W));g.rev(r+1+i,e,W);for(let k=0;k<o.value.length;k++)g.c[r+1+i][e+1+k]={ch:o.value[k],f:'fg',b:false,r:true}}});
 kr.forEach((row,i)=>row.forEach(([kx,k,t])=>{const e=g.put(r+h-1-kr.length+i,x+1+kx,k,'cyan',{b:true});g.put(r+h-1-kr.length+i,e+1,t)}))}
export function tuiPage(g,pal,title,fonturl){const p=pals[pal],W=g.w*CW+PAD*2,H=g.h*CH+PAD*2;return {w:W,h:H,html:`<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>${title}</title>
<script src="./support.js"></script>
</head>
<body>
<x-dc>
<helmet>
<link rel="stylesheet" href="${fonturl.replace(/&/g,'&amp;')}">
<style>
body{margin:0}
</style>
</helmet>
<div style="width: ${W}px; height: ${H}px; box-sizing: border-box; padding: ${PAD}px; overflow: hidden; background: ${p.bg}; color: ${p.fg}; font-family: 'JetBrains Mono', Menlo, 'DejaVu Sans Mono', Consolas, monospace; font-size: 15px; line-height: ${CH}px; font-variant-ligatures: none">
${g.html(p)}
</div>
</x-dc>
<script type="text/x-dc" data-dc-script data-props='{"$preview":{"width":${W},"height":${H}}}'>
class Component extends DCLogic {
renderVals() { return {}; }
}
</script>
</body>
</html>
`}}
