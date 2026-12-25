import {notice,hint,isOpen,isAnyone,isAsking,needsLook} from './data.mjs';
export const themes={
 light:{desk:'#C3CDD6',bar:'#E9EDF1',bg:'#F6F6F7',text:'#1D1D1F',sub:'#63636A',line:'#DCDCE0',ctl:'#FFFFFF',ctlLine:'#C4C4CA',field:'#FFFFFF',seg:'#E3E3E7',hover:'#E8E8EC',link:'#0058C4',pri:'#0058C4',ok:'#1B7332',warn:'#8F4700',warnBg:'#FFF1DC',bad:'#B3261E',iconOn:'#D2D9E0',edge:'rgba(0,0,0,.16)'},
 dark:{desk:'#1A222B',bar:'#2A333D',bg:'#2A2A2D',text:'#F2F2F4',sub:'#B0B0B6',line:'#3D3D42',ctl:'#4A4A50',ctlLine:'#5E5E65',field:'#1F1F22',seg:'#1F1F22',hover:'#36363A',link:'#7DB7FF',pri:'#1463D0',ok:'#5FD07A',warn:'#FFB84D',warnBg:'#40321A',bad:'#FF8A80',iconOn:'#45505C',edge:'rgba(255,255,255,.16)'}};
const FONT=`font-family: -apple-system, BlinkMacSystemFont, 'SF Pro Text', Inter, 'Helvetica Neue', sans-serif; font-size: 13px; line-height: 16px`;
const esc=s=>String(s).replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/"/g,'&quot;').replace(/'/g,'’');
const ic=(d,c,s=12,w=1.6)=>`<svg aria-hidden="true" width="${s}" height="${s}" viewBox="0 0 16 16" fill="none" stroke="${c}" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round" style="flex: none; display: block">${d}</svg>`;
const teeth=[0,1,2,3,4,5,6,7].map(i=>{const a=i*Math.PI/4,p=r=>`${(8+r*Math.cos(a)).toFixed(1)} ${(8+r*Math.sin(a)).toFixed(1)}`;return `M${p(4.9)}L${p(6.6)}`}).join('');
const WALL='<path d="M8 1.5v3M8 11.5v3"/>',THRU='<path d="M1.5 8h12M10 4.5L13.5 8 10 11.5"/>';
const G={check:'<circle cx="8" cy="8" r="6.5"/><path d="M5 8.2l2.1 2.1L11 6"/>',warn:'<path d="M8 2l6.5 11.5h-13z"/><path d="M8 6.5v3.2M8 11.6v.1"/>',cross:'<circle cx="8" cy="8" r="6.5"/><path d="M5.8 5.8l4.4 4.4M10.2 5.8l-4.4 4.4"/>',
 wait:'<circle cx="8" cy="8" r="6.5" stroke-dasharray="2.6 2.5"/>',off:'<circle cx="8" cy="8" r="6.5"/><path d="M5 8h6"/>',tick:'<path d="M3 8.5l3.2 3.2L13 4.8"/>',
 right:'<path d="M2.5 8h11M9.5 4l4 4-4 4"/>',left:'<path d="M13.5 8h-11M6.5 4l-4 4 4 4"/>',chevR:'<path d="M6 3.5L10.5 8 6 12.5"/>',chevL:'<path d="M10 3.5L5.5 8l4.5 4.5"/>',chevD:'<path d="M4 6l4 4 4-4"/>',
 search:'<circle cx="7" cy="7" r="4.5"/><path d="M10.4 10.4L14 14"/>',more:'<path d="M3.5 8h.01M8 8h.01M12.5 8h.01"/>',rescan:'<path d="M13.5 8a5.5 5.5 0 1 1-1.7-4M13.5 2v3h-3"/>',
 gear:`<circle cx="8" cy="8" r="4.6"/><circle cx="8" cy="8" r="1.6"/><path stroke-width="2.2" d="${teeth}"/>`,key:'<circle cx="5" cy="8" r="3"/><path d="M8 8h6.5M12 8v2.5"/>',
 idle:'<path d="M9.5 1.5v13"/><path d="M1.5 8h4.5M3.8 5.8L6 8l-2.2 2.2"/>',active:WALL+THRU,problem:'<path d="M7 1.5v3M7 11.5v3M1.5 8h7"/><path d="M12.5 4.2v5M12.5 12v.1" stroke-width="2.3"/>'};
const save=(c,on)=>`<svg aria-hidden="true" width="14" height="14" viewBox="0 0 16 16" fill="${on?c.text:'none'}" stroke="${c.text}" stroke-width="1.5" stroke-linejoin="round" style="display: block"><path d="M4 2h8v12l-4-3-4 3z"/></svg>`;
const ell='min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap';
// Middle truncation, as NSTextField does it: the end of an alias is what tells two hosts apart.
const short=(s,n=30)=>s.length<=n?s:s.slice(0,Math.ceil(n*.55))+'…'+s.slice(-Math.floor(n*.43));
const mid=(s,st='')=>`<span title="${esc(s)}" style="${ell}; ${st}">${esc(short(s))}</span>`;
const css=t=>{const c=themes[t];return `.row-${t}:hover,.plain-${t}:hover{background:${c.hover}}\n.t-${t} input::placeholder{color:${c.sub};opacity:1}\n.t-${t} :focus-visible{outline:3px solid ${c.link};outline-offset:-1px}`};
export function doc({title,w,h,body,used}){return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>${esc(title)}</title>
<script src="./support.js"></script>
</head>
<body>
<x-dc>
<helmet>
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600&amp;display=swap">
<style>
body{margin:0}
a{color:inherit;text-decoration:none}
button,input{font:inherit;color:inherit;margin:0}
${used.map(css).join('\n')}
</style>
</helmet>
<div style="width: ${w}px; height: ${h}px; display: flex; overflow: hidden; ${FONT}">
${body}
</div>
</x-dc>
<script type="text/x-dc" data-dc-script data-props='{"$preview":{"width":${w},"height":${h}}}'>
class Component extends DCLogic {
renderVals() { return {}; }
}
</script>
</body>
</html>
`}
export function desk(theme,body,icon='active'){const c=themes[theme],lab={idle:'Forward Port, no tunnels',active:'Forward Port, tunnels running',problem:'Forward Port, needs attention'}[icon];return `<section class="t-${theme}" style="flex: none; width: 460px; height: 700px; box-sizing: border-box; position: relative; overflow: hidden; background: ${c.desk}; color: ${c.text}">
<div style="height: 28px; background: ${c.bar}; display: flex; justify-content: flex-end; align-items: center; padding: 0 40px"><button aria-label="${lab}" style="width: 34px; height: 24px; border: 0; border-radius: 5px; background: ${c.iconOn}; display: flex; align-items: center; justify-content: center; padding: 0">${ic(G[icon],c.text,17,1.7)}</button></div>
<div style="position: absolute; top: 34px; left: 40px; width: 380px; height: 630px; box-sizing: border-box; display: flex; flex-direction: column; overflow: hidden; background: ${c.bg}; border-radius: 12px; box-shadow: 0 0 0 1px ${c.edge}, 0 14px 36px rgba(0,0,0,.28)">
${body}
</div>
</section>`}
/* controls */
const filter=(theme,ph,id,val='')=>{const c=themes[theme];return `<label for="${id}-${theme}" style="display: flex; align-items: center; gap: 6px; height: 26px; box-sizing: border-box; padding: 0 8px; background: ${c.field}; border: 1px solid ${c.ctlLine}; border-radius: 6px">${ic(G.search,c.sub,13)}<input id="${id}-${theme}" type="search" aria-label="${ph}" placeholder="${ph}"${val?` value="${val}"`:''} style="flex: 1; min-width: 0; height: 22px; border: 0; padding: 0; background: transparent; outline-offset: 3px"></label>`};
const btn=(c,t,{label,pri}={})=>`<button${label?` aria-label="${esc(label)}"`:''} style="flex: none; height: 22px; padding: 0 9px; border: 1px solid ${pri?c.pri:c.ctlLine}; border-radius: 5px; background: ${pri?c.pri:c.ctl}; ${pri?'color: #FFFFFF; ':''}white-space: nowrap">${t}</button>`;
const lbtn=(c,t,href,pri)=>`<a href="${href}" style="flex: none; height: 20px; line-height: 20px; padding: 0 9px; border: 1px solid ${pri?c.pri:c.ctlLine}; border-radius: 5px; background: ${pri?c.pri:c.ctl}; ${pri?'color: #FFFFFF; ':''}white-space: nowrap">${t}</a>`;
const iconBtn=(theme,g,label,href)=>{const c=themes[theme],st=`flex: none; width: 26px; height: 26px; padding: 0; border: 0; border-radius: 6px; background: transparent; display: flex; align-items: center; justify-content: center`,i=g.startsWith('<svg')?g:ic(g,c.text,15);return href?`<a class="plain-${theme}" href="${href}" aria-label="${label}" title="${label}" style="${st}">${i}</a>`:`<button class="plain-${theme}" aria-label="${label}" title="${label}" style="${st}">${i}</button>`};
const combo=(c,t,label,alabel,{open,href}={})=>{const st=`box-sizing: border-box; width: 21px; height: 20px; padding: 0; border: 0; border-left: 1px solid ${c.ctlLine}; display: flex; align-items: center; justify-content: center; background: ${open?c.hover:'transparent'}`,i=ic(G.chevD,c.text,11);
 return `<span style="flex: none; display: flex; height: 22px; box-sizing: border-box; border: 1px solid ${c.ctlLine}; border-radius: 5px; background: ${c.ctl}"><button aria-label="${esc(label)}" style="height: 20px; padding: 0 9px; border: 0; background: transparent">${t}</button>${href?`<a href="${href}" aria-label="${esc(alabel)}" style="${st}">${i}</a>`:`<button aria-label="${esc(alabel)}" style="${st}">${i}</button>`}</span>`};
// items: '-' or [label, {on, href, tick}]. A tick column appears when any item has `on`.
const menu=(theme,items,pos,w=236)=>{const c=themes[theme],ticks=items.some(i=>i[1]&&'on' in i[1]);return `<div style="position: absolute; z-index: 2; ${pos}; width: ${w}px; padding: 5px; box-sizing: border-box; background: ${c.bg}; border-radius: 8px; box-shadow: 0 0 0 1px ${c.edge}, 0 8px 22px rgba(0,0,0,.28)">${items.map(it=>{if(it=='-')return `<div style="height: 1px; margin: 4px 9px; background: ${c.line}"></div>`;
 const [t,o={}]=it,st=`display: flex; align-items: center; gap: 6px; box-sizing: border-box; width: 100%; height: 24px; padding: 0 9px; border: 0; border-radius: 4px; background: transparent; text-align: left; white-space: nowrap`,b=(ticks?`<span style="flex: none; width: 12px">${o.on?ic(G.tick,c.text,12,2):''}</span>`:'')+esc(t);return o.href?`<a class="plain-${theme}" href="${o.href}" style="${st}">${b}</a>`:`<button class="plain-${theme}" ${'on' in o?`aria-pressed="${!!o.on}" `:''}style="${st}">${b}</button>`}).join('')}</div>`};
const head=(c,t)=>`<h2 style="margin: 0; padding: 10px 16px 4px; font-size: 11px; line-height: 14px; font-weight: 600; color: ${c.sub}">${t}</h2>`;
const foot=(c,l,r)=>`<div style="flex: none; position: relative; height: 40px; box-sizing: border-box; padding: 0 10px 0 16px; display: flex; align-items: center; justify-content: space-between; border-top: 1px solid ${c.line}">${l}${r}</div>`;
const empty=(c,{title,text,btns=''})=>`<div style="flex: 1; min-height: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; padding: 16px 36px 40px; text-align: center"><p style="margin: 0; font-weight: 600; overflow-wrap: anywhere">${esc(title)}</p><p style="margin: 0; color: ${c.sub}; text-wrap: pretty; overflow-wrap: anywhere">${esc(text)}</p>${btns?`<div style="display: flex; gap: 8px; margin-top: 8px">${btns}</div>`:''}</div>`;
const banner=(c,{text,b='',g=G.warn})=>`<div role="status" style="flex: none; display: flex; align-items: flex-start; gap: 8px; padding: 10px 16px; background: ${c.warnBg}; border-bottom: 1px solid ${c.line}"><span style="padding-top: 1px">${ic(g,c.warn,14)}</span><span style="flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: flex-start; gap: 8px"><span style="text-wrap: pretty">${esc(text)}</span>${b}</span></div>`;
const stat=(c,g,col,t)=>`<span style="display: flex; align-items: center; gap: 4px; min-width: 0; color: ${c[col]}">${ic(G[g],c[col],11)}<span style="${ell}">${t}</span></span>`;
/* host list */
// A host that dropped is not under "Connected".
export const groups=l=>[['Needs login',l.filter(h=>h.login)],['Disconnected',l.filter(h=>h.lost)],['Reconnecting',l.filter(h=>h.re)],['Connected',l.filter(h=>!h.login&&!h.lost&&!h.re)]].filter(g=>g[1].length);
const tcount=n=>n==0?'No tunnels':n==1?'1 tunnel':`${n} tunnels`;
export function hostList(theme,d,o={}){const c=themes[theme],s=theme=='dark'?'Dark':'';
 const row=(h,conn)=>{const st=h.re?stat(c,'wait','sub','Reconnecting'):h.login?stat(c,'key','warn','Needs login'):h.lost?stat(c,'cross','bad','Disconnected'):conn?stat(c,'check','ok','Connected'):h.down?stat(c,'cross','bad','Unreachable'):`<span style="color: ${c.sub}">${h.via||h.blocked?'Not checked':'Reachable'}</span>`;
  const sub=conn?(h.n?`${tcount(h.n)}${h.ports?': '+h.ports:''}`:tcount(0)):h.via?`Through ${h.via}`:h.user;
  return `<li><a class="row-${theme}" href="HostServerPorts${s}.dc.html" style="display: flex; align-items: center; gap: 10px; height: 42px; margin: 0 6px; padding: 0 8px 0 10px; border-radius: 6px"><span style="flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px">${mid(h.name,'font-weight: 500')}<span style="display: flex; gap: 8px; font-size: 11px; line-height: 14px; color: ${c.sub}">${h.mark?`<span style="flex: none; display: flex; align-items: center; gap: 4px; color: ${c.warn}">${ic(G.warn,c.warn,11)}${h.mark}</span>`:''}<span title="${esc(sub)}" style="${ell}">${esc(sub)}</span></span></span><span style="flex: none; font-size: 11px">${st}</span>${ic(G.chevR,c.sub,11)}</a></li>`};
 const ul=x=>`<ul style="margin: 0; padding: 0; list-style: none">\n${x.join('\n')}\n</ul>`;
 const tl=o.tunnels??{text:'4 active, 2 not running'};
 const top=`<a class="row-${theme}" href="Tunnels${s}.dc.html" style="display: flex; align-items: center; gap: 10px; height: 34px; margin: 6px 6px 0; padding: 0 8px 0 10px; border-radius: 6px"><span style="flex: 1; font-weight: 500">Tunnels</span><span style="flex: none; font-size: 11px">${tl.warn?stat(c,'warn','warn',tl.text):`<span style="color: ${c.sub}">${tl.text}</span>`}</span>${ic(G.chevR,c.sub,11)}</a>`;
 const body=o.empty?empty(c,o.empty(c)):`<div style="flex: 1; min-height: 0; overflow-y: auto; padding-bottom: 6px">
${top}
${groups(d.connected).map(([t,l])=>head(c,t)+'\n'+ul(l.map(h=>row(h,true)))).join('\n')}
${head(c,`Other hosts (${d.others.length})`)}
${ul(d.others.map(h=>row(h,false)))}
</div>`;
 const gear=o.gear?menu(theme,[['Settings…',{href:'WinSettings.dc.html'}],'-',['Quit Forward Port…',{href:'WinQuit.dc.html'}]],'right: 10px; bottom: 36px',190):'';
 return `<div style="flex: none; padding: 12px 12px 10px; border-bottom: 1px solid ${c.line}">${filter(theme,'Filter hosts','f',o.query)}</div>
${o.banner?banner(c,o.banner(c)):''}
${body}
${foot(c,`<a class="plain-${theme}" href="WinAddHost.dc.html" style="height: 26px; line-height: 26px; margin-left: -8px; padding: 0 8px; border-radius: 6px">Add Host…</a>`,iconBtn(theme,G.gear,'Settings and more',o.gear?`${s?'HostListDark':'Main'}.dc.html`:`HostListGear${s}.dc.html`)+gear)}`}
/* tunnel rows, shared by the host page and the Tunnels page */
const REF=['cross','bad','Refused'],SHUT=['warn','warn','Closed'],LIS=['check','ok','Listening'];
const ST={listening:LIS,stopped:LIS,probing:['wait','sub','Not open yet'],held:SHUT,closed:SHUT,changed:SHUT,inuse:REF,low:REF,disabled:REF,reconnecting:['wait','sub','Reconnecting'],off:['off','sub','Not running'],lost:['cross','bad','Stopped']};
const OPEN={server:['check','ok','Server only'],kept:['check','ok','Server only'],anyone:['warn','warn','Open to anyone'],unknown:['warn','warn','Not confirmed']};
const saveMenu=t=>[[`Copy “${t.dir=='L'?t.mac:'localhost:'+t.srv}”`],...(t.dir=='L'?[['Open in Browser']]:[]),'-',...(t.saved?[['Start at Login',{on:t.login}],['Reconnect Automatically',{on:t.auto}],'-',['Remove from Saved',{on:false}]]:[['Save Tunnel']])];
function tunnel(theme,t,{host,user,caption,open,href}={}){const c=themes[theme],L=t.dir=='L',[g,col,txt]=!L&&isOpen(t)?OPEN[t.acc]:ST[t.st],pn=t.was?`${t.proc}, was ${t.was}`:t.proc;
 const status=`<span style="font-size: 11px; line-height: 14px; display: flex">${stat(c,g,col,txt)}</span>`,proc=t.st=='stopped'?`<span style="font-size: 11px; line-height: 14px; display: flex">${stat(c,'warn','warn','No answer')}</span>`:`<span title="${esc(pn)}" style="${ell}; font-size: 11px; line-height: 14px; color: ${c.sub}">${esc(pn)}</span>`;
 const cs='min-width: 0; display: flex; flex-direction: column; gap: 1px; font-variant-numeric: tabular-nums',off=t.st=='off'||t.st=='lost',ref=['inuse','low','disabled'].includes(t.st);
 const n=notice(t,host,'this Mac',user),act=isAsking(t)?btn(c,t.unsure?'Open Anyway':'Open to Anyone')+btn(c,'Keep Closed',{pri:true}):['inuse','low'].includes(t.st)?btn(c,'Choose Server Port…'):isOpen(t)&&t.acc=='unknown'?btn(c,'Check Again'):t.was?btn(c,'OK'):'';
 const verb=off?'Start':ref?'Retry':'Stop',ctl=isAsking(t)?'':t.st=='probing'?btn(c,'Cancel',{label:`Cancel exposing port ${t.mac}`}):combo(c,verb,`${verb} tunnel ${t.mac}`,`More for tunnel ${t.mac}`,{open,href});
 const flags=[t.login&&'starts at login',t.auto&&'reconnects'].filter(Boolean).join(', ');
 return `<li style="position: relative">${caption?`<div style="display: flex; justify-content: space-between; gap: 12px; padding: 6px 16px 0; font-size: 11px; line-height: 14px; color: ${c.sub}"><span title="${esc(host)}" style="${ell}">${esc(short(host,34))}</span><span style="flex: none">${flags?flags[0].toUpperCase()+flags.slice(1):''}</span></div>`:''}<div style="display: flex; align-items: center; gap: 8px; height: 38px; padding: 0 12px 0 16px"><span style="flex: 0 0 110px; ${cs}"><span style="font-weight: 500">${t.mac}</span>${L?status:proc}</span>${ic(L?G.right:G.left,c.text,14)}<span style="flex: 1; ${cs}"><span style="font-weight: 500">${t.srv}</span>${L?proc:status}</span>${iconBtn(theme,save(c,t.saved),t.saved?'Remove from saved':'Save tunnel')}${ctl}</div>${n?`<div style="padding: 2px 16px 10px; display: flex; flex-direction: column; gap: 8px; font-size: 12px; line-height: 15px"><p style="margin: 0; text-wrap: pretty; overflow-wrap: anywhere">${esc(n)}</p>${act?`<div style="display: flex; justify-content: flex-end; gap: 8px; font-size: 13px">${act}</div>`:''}</div>`:''}${open?menu(theme,saveMenu(t),`top: ${caption?52:32}px; right: 12px`):''}</li>`}
// No scan tool on the server: the user types the port instead of picking it.
export const byNumber=(title,text,srv,loc)=>(c,theme)=>{const f=(id,l,v)=>`<label for="${id}-${theme}" style="display: flex; align-items: center; justify-content: space-between; gap: 8px">${l}<input id="${id}-${theme}" inputmode="numeric" value="${v}" style="width: 84px; height: 24px; box-sizing: border-box; padding: 0 7px; background: ${c.field}; border: 1px solid ${c.ctlLine}; border-radius: 5px; font-variant-numeric: tabular-nums"></label>`;
 return `<div style="flex: 1; min-height: 0; padding: 14px 16px; display: flex; flex-direction: column; gap: 6px"><h2 style="margin: 0; font-size: 13px; line-height: 16px; font-weight: 600">${esc(title)}</h2><p style="margin: 0; color: ${c.sub}; text-wrap: pretty">${esc(text)}</p><div style="margin-top: 12px; display: flex; flex-direction: column; gap: 8px">${f('nsrv','Port on the server',srv)}${f('nloc','Port on this Mac',loc)}</div><div style="display: flex; justify-content: flex-end; gap: 8px; margin-top: 10px">${btn(c,'Hide Host')}${btn(c,'Forward',{pri:true})}</div></div>`};
/* one host */
const HS={connected:h=>['check','ok',`Connected, ${h.ms.toLocaleString('en-US')} ms`],connecting:()=>['wait','sub','Connecting'],unreachable:()=>['cross','bad','Unreachable'],reconnecting:()=>['wait','sub','Reconnecting, try 3'],lost:()=>['cross','bad','Disconnected'],login:()=>['key','warn','Waiting for login'],needslogin:()=>['key','warn','Needs login'],elsewhere:()=>['wait','sub','Logging in'],blocked:()=>['cross','bad','Blocked']};
export function hostDetail(theme,h,o={}){const c=themes[theme],s=theme=='dark'?'Dark':'',tab=o.tab??'server',flow=h.name=='atlas-staging'&&!o.still;
 const [g,col,txt]=HS[h.state??'connected'](h);
 const visible=h.mac.filter(p=>!p.sys),sys=h.mac.length-visible.length;
 const top=`<div style="flex: none; position: relative; padding: 10px 10px 10px 8px; display: flex; align-items: flex-start; gap: 6px; border-bottom: 1px solid ${c.line}">
${iconBtn(theme,G.chevL,'Back to hosts',`${s?'HostListDark':'Main'}.dc.html`)}
<div style="flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px"><h1 style="margin: 0; font-size: 13px; line-height: 16px; font-weight: 600; overflow-wrap: anywhere">${esc(h.name)}</h1><span title="${esc(h.user)}" style="${ell}; font-size: 11px; line-height: 14px; color: ${c.sub}">${esc(h.user)}</span></div>
<span style="flex: none; height: 26px; display: flex; align-items: center; font-size: 11px">${stat(c,g,col,txt)}</span>
${iconBtn(theme,G.more,'Host actions',flow?(o.more?`HostServerPorts${s}.dc.html`:`HostMore${s}.dc.html`):undefined)}${o.more?menu(theme,[['Disconnect and Stop 3 Tunnels'],['Hide Host']],'top: 38px; right: 10px',226):''}
</div>`;
 if(o.msg)return top+'\n'+empty(c,o.msg(c));
 const tuns=h.tunnels.slice(0,3),names=['3306','5432','6379','9200','27017'];
 const tsec=`<div style="flex: none; padding-bottom: 8px; border-bottom: 1px solid ${c.line}">
${tuns.length?`<div style="display: flex; gap: 8px; padding: 10px 16px 4px; font-size: 11px; line-height: 14px; font-weight: 600; color: ${c.sub}"><span style="flex: 0 0 110px">This Mac</span><span style="flex: none; width: 14px"></span><span style="flex: 1">Server</span></div>
<ul aria-label="Active tunnels" style="margin: 0; padding: 0; list-style: none">
${tuns.map((t,i)=>tunnel(theme,t,{host:h.name,user:h.user.split('@')[0],open:o.tunnelMenu===i,href:flow&&i==0?`${o.tunnelMenu===0?'HostServerPorts':'HostTunnelMenu'}${s}.dc.html`:undefined})).join('\n')}
</ul>${h.tunnels.length>3?`\n<a class="plain-${theme}" href="TunnelsHost.dc.html" style="display: inline-block; height: 24px; line-height: 24px; margin: 4px 8px 0; padding: 0 8px; border-radius: 5px; color: ${c.link}">Show All ${h.tunnels.length} Tunnels</a>`:''}`:`<p style="margin: 0; padding: 14px 16px 6px; color: ${c.sub}">No active tunnels.${o.list?'':tab=='server'?' Forward a port below to start one.':' Expose a port below to start one.'}</p>`}
</div>`;
 const seg=(id,label,n,href)=>{const on=tab==id;return `<a href="${href}" ${on?'aria-current="true" ':''}style="flex: 1; min-width: 0; height: 22px; line-height: 22px; text-align: center; border-radius: 5px; ${on?`background: ${c.ctl}; box-shadow: 0 0 0 1px ${c.ctlLine}; font-weight: 600`:''}">${label}${n===null?'':` (${n})`}</a>`};
 const pinfo=p=>{const u=!p.proc,h2=u&&hint[p.port]?`, ${p.port} is usually ${hint[p.port]}`:'';return `<span style="flex: 0 0 44px; text-align: right; font-weight: 500; font-variant-numeric: tabular-nums">${p.port}</span><span style="flex: 1; min-width: 0; display: flex; flex-direction: column"><span title="${esc(p.proc??'Unknown program')}" style="${ell}${u?`; color: ${c.sub}`:''}">${esc(p.proc??'Unknown')}</span><span title="${esc(p.bind+h2)}" style="${ell}; font-size: 11px; line-height: 14px; color: ${c.sub}">${esc(p.bind+h2)}</span></span>`};
 const on=(t,any)=>`<span style="flex: none; font-size: 11px">${any?stat(c,'warn','warn',t):stat(c,'check','ok',t)}</span>`;
 const acc=p=>`<span style="flex: none; font-size: 11px">${stat(c,...{server:['check','ok'],anyone:['warn','warn'],probing:['wait','sub'],unknown:['warn','warn'],closed:['warn','warn']}[p.access],p.access=='probing'?'Checking, not open yet':`${{server:'Server only',anyone:'Open to anyone',unknown:'Not confirmed',closed:'Closed'}[p.access]}, port ${p.srv}`)}</span>`;
 const form=(p,f)=>`<div style="padding: 2px 16px 12px 68px; display: flex; flex-direction: column; gap: 10px"><p style="margin: 0; display: flex; gap: 7px">${f.warn?`<span style="padding-top: 1px">${ic(G.warn,c.warn,14)}</span>`:''}<span style="text-wrap: pretty">${esc(f.text)}</span></p>${f.label?`<label for="port-${theme}" style="display: flex; align-items: center; gap: 8px">${esc(f.label)}<input id="port-${theme}" inputmode="numeric" value="${f.value}" style="width: 66px; height: 22px; box-sizing: border-box; padding: 0 7px; background: ${c.field}; border: 1px solid ${c.ctlLine}; border-radius: 5px; font-variant-numeric: tabular-nums"></label>`:''}<div style="display: flex; justify-content: flex-end; gap: 8px">${f.danger?btn(c,f.ok):''}${f.back?lbtn(c,'Cancel',f.back,f.danger):btn(c,'Cancel',{pri:f.danger})}${f.danger?'':btn(c,f.ok,{pri:true})}</div></div>`;
 const row=p=>{const t=o.at===p.port,srv=tab=='server',f=t&&o.form,m=t&&o.menu;
  const live=flow&&((srv&&p.port==3100)||(!srv&&p.port==4000)),base=srv?'HostServerPorts':'HostMacPorts',href=live?`${m?base:base+'Menu'}${s}.dc.html`:undefined;
  const ctl=f?'':p.at?on(`At ${p.at}`):p.access?acc(p):srv?combo(c,'Forward',`Forward port ${p.port} to this Mac`,`Choose local port for ${p.port}`,{open:m,href}):combo(c,'Expose',`Expose port ${p.port} on the server only`,`Choose who can connect to port ${p.port}`,{open:m,href});
  const items=srv?[[`Forward to localhost:${p.port}`],['Choose Local Port…',{href:`HostChoosePort${s}.dc.html`}]]:[['Expose on the Server Only'],['Open to Anyone…',{href:`HostMacPortsConfirm${s}.dc.html`}],'-',['Choose Server Port…',{href:`HostChooseServerPort${s}.dc.html`}]];
  return `<li style="position: relative${f?`; background: ${f.danger||f.warn?c.warnBg:c.hover}`:''}"><div style="display: flex; align-items: center; gap: 12px; height: 36px; padding: 0 12px">${pinfo(p)}${ctl}</div>${f?form(p,f):''}${m?menu(theme,items,'top: 32px; right: 12px'):''}</li>`};
 const src=tab=='server'?h.server:visible,shown=o.query?src.filter(p=>`${p.port} ${p.proc}`.includes(o.query)):src;
 const lst=o.body?o.body(c,theme):o.list?empty(c,o.list(c)):`<ul aria-label="${tab=='server'?'Ports listening on the server':'Ports listening on this Mac'}" style="flex: 1; min-height: 0; overflow-y: auto; margin: 0; padding: 0 0 6px; list-style: none">
${shown.map(row).join('\n')}${tab=='mac'&&sys?`\n<li><button class="plain-${theme}" style="height: 24px; margin: 4px 8px 0 60px; padding: 0 8px; border: 0; border-radius: 5px; background: transparent; color: ${c.link}">Show ${sys} System Ports</button></li>`:''}
</ul>`;
 return `${top}
${o.banner?banner(c,o.banner(c)):''}
${tsec}
<div style="flex: none; padding: 10px 12px 8px; display: flex; flex-direction: column; gap: 8px">
<nav aria-label="Ports to show" style="display: flex; gap: 2px; padding: 2px; border-radius: 7px; background: ${c.seg}">${seg('server','Server Ports',o.scanning||o.noCount?null:o.count??h.server.length,`HostServerPorts${s}.dc.html`)}${seg('mac','This Mac’s Ports',visible.length,`HostMacPorts${s}.dc.html`)}</nav>
${o.body?'':filter(theme,'Filter by port or program','p',o.query)}${o.note?`<p style="margin: 0 4px; font-size: 11px; line-height: 14px; color: ${c.sub}; text-wrap: pretty">${esc(o.note)}</p>`:''}
</div>
${lst}
${foot(c,`<span style="font-size: 11px; color: ${c.sub}">${o.scanning?'Scanning…':o.unscanned?'Not scanned':`Scanned ${h.scanned}`}</span>`,iconBtn(theme,G.rescan,'Scan again'))}`}
/* all tunnels */
export function tunnels(theme,list,o={}){const c=themes[theme],s=theme=='dark'?'Dark':'';
 const bad=needsLook,A=list.filter(t=>t.st!='off'&&bad(t)),B=list.filter(t=>t.st!='off'&&!bad(t)),C=list.filter(t=>t.st=='off');
 const sec=(t,x)=>x.length?`${head(c,`${t} (${x.length})`)}\n<ul style="margin: 0; padding: 0; list-style: none">\n${x.map(y=>tunnel(theme,y,{host:y.host,caption:true,open:o.open===y})).join('\n')}\n</ul>`:'';
 return `<div style="flex: none; padding: 10px 12px 10px 8px; display: flex; flex-direction: column; gap: 8px; border-bottom: 1px solid ${c.line}"><div style="display: flex; align-items: center; gap: 6px">${iconBtn(theme,G.chevL,'Back to hosts',`${s?'HostListDark':'Main'}.dc.html`)}<h1 style="flex: 1; margin: 0; font-size: 13px; line-height: 16px; font-weight: 600">Tunnels</h1><button aria-label="Show tunnels for: ${o.scope??'all hosts'}" style="flex: none; max-width: 230px; height: 22px; box-sizing: border-box; padding: 0 7px 0 9px; border: 1px solid ${c.ctlLine}; border-radius: 5px; background: ${c.ctl}; display: flex; align-items: center; gap: 6px"><span style="${ell}">${esc(short(o.scope??'All Hosts',26))}</span>${ic(G.chevD,c.text,11)}</button></div><div style="padding-left: 4px">${filter(theme,'Filter by port, program or host','t')}</div></div>
${list.length?`<div style="flex: 1; min-height: 0; overflow-y: auto; padding-bottom: 6px">
<div style="display: flex; gap: 8px; padding: 10px 16px 0; font-size: 11px; line-height: 14px; font-weight: 600; color: ${c.sub}"><span style="flex: 0 0 110px">This Mac</span><span style="flex: none; width: 14px"></span><span style="flex: 1">Server</span></div>
${sec('Needs a look',A)}
${sec('Active',B)}
${sec('Saved, not running',C)}
</div>`:empty(c,{title:'No tunnels yet',text:'Pick a host, then forward one of its ports. Tunnels you save stay here after they stop.',btns:lbtn(c,'Choose a Host',`${s?'HostListDark':'Main'}.dc.html`)})}`}
/* separate windows: a popover closes on an outside click, so nothing that needs typing lives in it */
export function win(theme,o,h){const c=themes[theme],mono=`font-family: ui-monospace, 'SF Mono', Menlo, Consolas, monospace; font-size: 12px; line-height: 17px; overflow-wrap: anywhere`;
 const field=f=>`<label for="${f.id}-${theme}" style="display: flex; flex-direction: column; gap: 5px; ${f.st??'min-width: 0'}">${esc(f.label)}<input id="${f.id}-${theme}" type="${f.type??'password'}" value="${f.value??''}"${f.ph?` placeholder="${f.ph}"`:''} autocomplete="off" style="width: 100%; height: 26px; box-sizing: border-box; padding: 0 8px; background: ${c.field}; border: 1px solid ${f.error?c.bad:c.ctlLine}; border-radius: 6px"></label>${f.error?`<p role="alert" style="margin: -4px 0 0; font-size: 12px">${stat(c,'cross','bad',f.error)}</p>`:''}`;
 const chk=(t,on,sub)=>`<label style="display: flex; gap: 8px"><input type="checkbox"${on?' checked':''} style="flex: none; width: 14px; height: 14px; margin: 1px 0 0; accent-color: ${c.pri}"><span>${esc(t)}${sub?`<span style="display: block; font-size: 11px; line-height: 14px; color: ${c.sub}">${esc(sub)}</span>`:''}</span></label>`;
 const code=(l,v)=>`<div style="display: flex; flex-direction: column; gap: 3px"><span style="font-size: 11px; line-height: 14px; color: ${c.sub}">${l}</span><span style="${mono}">${v}</span></div>`;
 const api={c,field,chk,code,btn:(t,p)=>btn(c,t,{pri:p}),mono,esc,down:ic(G.chevD,c.text,11)};
 return `<section class="t-${theme}" style="flex: none; width: 520px; height: ${h}px; box-sizing: border-box; padding: 0 40px; display: flex; flex-direction: column; align-items: center; justify-content: center; background: ${c.desk}; color: ${c.text}"><div role="dialog" aria-label="${esc(o.title)}" style="width: 440px; box-sizing: border-box; background: ${c.bg}; border-radius: 11px; box-shadow: 0 0 0 1px ${c.edge}, 0 14px 36px rgba(0,0,0,.28)">${o.bar?`<div style="height: 30px; line-height: 30px; text-align: center; font-weight: 600; border-bottom: 1px solid ${c.line}">${o.bar}</div>`:''}<div style="display: flex; gap: 16px; padding: 20px">${o.bar?'':`<span style="flex: none; width: 44px; height: 44px; border-radius: 10px; background: ${o.warn?c.warnBg:c.seg}; display: flex; align-items: center; justify-content: center">${ic(o.warn?G.warn:G.active,o.warn?c.warn:c.text,24,1.5)}</span>`}<div style="flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 12px">${o.bar?'':`<h1 style="margin: 0; font-size: 14px; line-height: 18px; font-weight: 600; overflow-wrap: anywhere; text-wrap: pretty">${esc(o.title)}</h1>`}${o.body(api)}${o.btns?`<div style="display: flex; justify-content: flex-end; gap: 8px; padding-top: 4px; flex-wrap: wrap">${o.btns(api)}</div>`:''}</div></div></div></section>`}
export function icons(theme){const c=themes[theme];return `<section class="t-${theme}" style="flex: none; width: 520px; height: 260px; box-sizing: border-box; background: ${c.bg}; color: ${c.text}"><div style="height: 28px; background: ${c.bar}; display: flex; justify-content: space-around; align-items: center">${['idle','active','problem'].map(g=>ic(G[g],c.text,17,1.7)).join('')}</div><div style="display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); padding-top: 36px; text-align: center">${[['idle','Idle','No tunnels running'],['active','Active','At least one tunnel running'],['problem','Needs a look','A tunnel or a login needs you, or a port is open to anyone']].map(([g,a,b])=>`<div style="padding: 0 16px; display: flex; flex-direction: column; align-items: center; gap: 4px">${ic(G[g],c.text,68,1.6)}<h2 style="margin: 14px 0 0; font-size: 13px; line-height: 16px; font-weight: 600">${a}</h2><p style="margin: 0; font-size: 12px; line-height: 16px; color: ${c.sub}; text-wrap: pretty">${b}</p></div>`).join('')}</div></section>`}
