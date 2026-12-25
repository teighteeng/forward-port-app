import fs from 'fs';import * as D from './data.mjs';import * as V from './popover.mjs';import * as T from './tui.mjs';
const {demo,worst,P,allTunnels,badTunnels}=D,R=D.T,h=demo.host,H=o=>({...h,...o});
const out='canvas/project/';fs.rmSync(out,{recursive:true,force:true});fs.mkdirSync(out,{recursive:true});
const boards={},order=[],font=fs.readFileSync('fonturl.txt','utf8'),txt=[];
const add=(f,html,b)=>{if(boards[f])throw Error('twice '+f);fs.writeFileSync(out+f+'.dc.html',html);boards[f+'.dc.html']=b;order.push(f+'.dc.html')};
const solo=(f,t,title,body,x,y,page,o={})=>add(f,V.doc({title,w:460,h:700,body:V.desk(t,body,o.icon),used:[t]}),{x,y,w:460,h:700,title,page,...(o.play?{is_interactive:true}:{})});
const pos={};const place=(page,w,hh,cols)=>{const p=pos[page]??={x:0,y:0,n:0,rh:0};if(p.n==cols){p.x=0;p.y+=p.rh+120;p.n=0;p.rh=0}const q={x:p.x,y:p.y};p.x+=w+80;p.n++;p.rh=Math.max(p.rh,hh);return q};
const newRow=page=>{const p=pos[page];p.x=0;p.y+=p.rh+120;p.n=0;p.rh=0};
const duo=(f,title,fn,page='states',icon='active')=>add(f,V.doc({title,w:920,h:700,body:['light','dark'].map(t=>V.desk(t,fn(t),icon)).join('\n'),used:['light','dark']}),{...place(page,920,700,4),w:920,h:700,title,page});

/* 1. main flow, light and dark, linked for Play */
[['light','',0],['dark','Dark',820]].forEach(([t,s,y])=>{const L=(f,title,body,i,o)=>solo(f,t,title+(s?', dark':''),body,i*540,y,'popover',{play:true,...o});
 const d=(o)=>V.hostDetail(t,h,o);
 L(s?'HostListDark':'Main','Host list',V.hostList(t,demo),0);
 L('HostServerPorts'+s,'Host, server ports',d({}),1);
 L('HostMacPorts'+s,'Host, this Mac’s ports',d({tab:'mac'}),2);
 L('HostMacPortsMenu'+s,'Expose menu',d({tab:'mac',at:4000,menu:true}),3);
 L('HostMacPortsConfirm'+s,'Warning before opening to anyone',d({tab:'mac',at:4000,form:{danger:true,warn:true,text:'Anyone who can reach atlas-staging will be able to connect to port 4000 on this Mac.',ok:'Open to Anyone',back:`HostMacPorts${s}.dc.html`}}),4);
 L('HostChooseServerPort'+s,'Choosing the server port',d({tab:'mac',at:4000,form:{text:'Choose the port python3 gets on atlas-staging, for the server only. If the server would open it to anyone, you are asked first.',label:'Server port',value:4000,ok:'Expose',back:`HostMacPorts${s}.dc.html`}}),5);
 L('HostServerPortsMenu'+s,'Forward menu',d({at:3100,menu:true}),6);
 L('HostChoosePort'+s,'Choosing the local port',d({at:3100,form:{text:'Choose the port grafana gets on this Mac.',label:'Local port',value:3100,ok:'Forward',back:`HostServerPorts${s}.dc.html`}}),7);
 L('HostTunnelMenu'+s,'Tunnel menu, saved tunnel',d({tunnelMenu:0}),8);
 L('HostMore'+s,'Host actions menu',d({more:true}),9);
 L('HostListGear'+s,'Settings and quit menu',V.hostList(t,demo,{gear:true}),10);
 L('Tunnels'+s,'Tunnels, all hosts',V.tunnels(t,allTunnels),11);
});

/* 2. states */
const old=demo.others[6],lan=['studio-nas','lab-pi','print-box'].map((n,i)=>({name:n,user:`home@${n}.local`,blocked:true}));
const plain=h.mac.map(({access,srv,...p})=>p);// what this machine lists when no port is exposed on that host
const oldH={name:old.name,user:old.user,state:'unreachable',tunnels:[],server:[],mac:[]},git={name:'code-forge',user:'git@git.example.net',ms:38,tunnels:[],server:[],mac:[]},cedar={name:'cedar-build',user:'ci@build.example.net',ms:42,scanned:'just now',tunnels:[],server:[],mac:plain};
const M={noHosts:{title:'No hosts yet',text:'Forward Port reads your hosts from ~/.ssh/config and found none there.'},noHostMatch:{title:'No host matches “larch”',text:'The filter looks at host names, users and addresses.'},
 unreachable:{title:'Cannot reach old-wiki',text:'198.51.100.80 did not answer on port 22. Check that the server is on, and that you are on the right network or VPN.'},
 scanning:{title:'Scanning ports',text:'Reading what is listening on atlas-staging.'},noPorts:{title:'No ports found',text:'The scan found nothing listening on cedar-build. It looks again every 10 seconds.'},
 noMacPorts:{title:'Nothing to expose',text:'No program on this Mac is listening on a port.'},noMatch:{title:'No match for “mysql”',text:'The filter looks at port numbers and program names.'},
 noShell:{title:'code-forge has no shell',text:'The login works, but the server runs no commands, so its ports cannot be scanned. Git hosts usually work this way.'},
 noTool:{title:'Cannot scan cedar-build',text:'The server has none of the tools the scan needs (ss, netstat or lsof). You can still forward a port if you know its number.'},
 needs:{title:'atlas-staging needs you to log in',text:'The connection dropped, and reconnecting needs your passphrase, password or a code. The tunnels are stopped until then.'},
 elsewhere:{title:'Logging in from the terminal',text:'Finish the login there. If the terminal version closes, the login is cancelled.'},
 elsewhereT:{title:'Logging in from the menu bar',text:'Finish the login there. If the menu bar app closes, the login is cancelled.'},
 login:{title:'atlas-staging is waiting for you',text:'It asks for your key’s passphrase in a separate window.'},blocked:{title:'The host key of atlas-staging changed',text:'Forward Port did not connect. See what changed before you go on.'},
 back:{title:'Waiting for the connection',text:'The ports show again when atlas-staging is back.'},lost:{title:'The connection dropped',text:'Automatic reconnect is off for these tunnels.'}};
const W=(m,b)=>c=>({...m,...(b?{btns:b(c)}:{})});const B=(c,t,pri)=>`<button style="height: 22px; padding: 0 9px; border: 1px solid ${pri?c.pri:c.ctlLine}; border-radius: 5px; background: ${pri?c.pri:c.ctl};${pri?' color: #FFFFFF;':''} white-space: nowrap">${t}</button>`;
const badHosts={...demo,connected:[{...demo.connected[0],mark:'1 open to anyone'},{...demo.connected[1],mark:'1 not answering'}]};
const re={...demo,connected:demo.connected.map(q=>({...q,re:true}))};
const netText='macOS may be blocking the local network for Forward Port. 3 hosts could not be checked.',reText='The network changed. Reconnecting 4 tunnels.';
duo('StateHostsProblem','Hosts with a tunnel that needs a look',t=>V.hostList(t,badHosts,{tunnels:{text:'2 need a look',warn:true}}),'states','problem');
duo('StateHostsNetworkChanged','After sleep or a network change',t=>V.hostList(t,re,{tunnels:{text:'4 reconnecting'},banner:()=>({text:reText})}));
const drop={...demo,connected:[{...demo.connected[0],login:true},{...demo.connected[1],lost:true},{name:'birch-web-1',user:'deploy@198.51.100.11',n:1,ports:'8443'}],others:demo.others.slice(1)};
duo('StateHostsDropped','Hosts that dropped: needs login, disconnected',t=>V.hostList(t,drop,{tunnels:{text:'4 stopped, 1 active',warn:true}}),'states','problem');
duo('StateHostsNoLocalNetwork','macOS blocks the local network',t=>V.hostList(t,{connected:[],others:[...lan,...demo.others.slice(0,4)]},{tunnels:{text:'None active'},banner:c=>({text:netText,b:B(c,'Open System Settings')})}),'states','idle');
duo('StateHostsEmpty','No hosts',t=>V.hostList(t,demo,{empty:W(M.noHosts,c=>B(c,'Add Host…'))}),'states','idle');
duo('StateHostsNoMatch','Host filter with no match',t=>V.hostList(t,demo,{query:'larch',empty:W(M.noHostMatch,c=>B(c,'Clear Filter'))}));
const bare={tunnels:[]};
const det=(o,p)=>t=>V.hostDetail(t,o,{still:true,...p});
duo('StateLoginWaiting','Waiting for a login window',det(H({state:'login'}),{msg:W(M.login,c=>B(c,'Show Window'))}),'states','problem');
duo('StateNeedsLogin','Needs login after a failed reconnect, no window open',det(H({state:'needslogin',tunnels:h.tunnels.map(t=>({...t,st:'lost'}))}),{noCount:true,list:W(M.needs,c=>B(c,'Log In…',true))}),'states','problem');
duo('StateLoginElsewhere','Login open in the terminal version',det(H({state:'elsewhere'}),{msg:W(M.elsewhere)}));
duo('StateHostBlocked','Host key changed, not connected',det(H({state:'blocked'}),{msg:W(M.blocked,c=>B(c,'Show Details…'))}),'states','problem');
duo('StateUnreachable','Host unreachable',det(oldH,{msg:W(M.unreachable,c=>B(c,'Hide Host')+B(c,'Try Again'))}));
duo('StateScanning','Scanning',det(H(bare),{scanning:true,list:W(M.scanning)}));
duo('StateNoPorts','No ports on the server',det(cedar,{list:W(M.noPorts)}));
duo('StateNoMacPorts','No ports on this Mac',det({...cedar,mac:[]},{tab:'mac',list:W(M.noMacPorts)}));
duo('StateNoMatch','Port filter with no match',det(h,{query:'mysql',list:W(M.noMatch,c=>B(c,'Clear Filter'))}));
const unk=H({tunnels:[],server:h.server.map(p=>[4317,8080].includes(p.port)?{...p,at:undefined}:{...p,proc:null,at:undefined})});
duo('StateUnknownProgram','Programs the login cannot see',det(unk,{note:'Some names are missing because deploy can only see its own programs on this server.'}));
duo('StateNoShell','Host with no shell',det(git,{msg:W(M.noShell,c=>B(c,'Hide Host'))}));
duo('StateNoScanTool','No scan tool: forward a port by number',det(cedar,{noCount:true,unscanned:true,body:V.byNumber(M.noTool.title,'The server has none of the tools the scan needs (ss, netstat or lsof). Type the number of the port you want.',5432,5432)}));
const noScan='cedar-build cannot be scanned, so the app cannot check who could connect to port 4000 there. It may be open to anyone. Nothing is open yet.';
duo('ExposeNoScanTool','No scan tool: exposing always asks first',det(cedar,{tab:'mac',noCount:true,unscanned:true,at:4000,form:{danger:true,warn:true,text:noScan,ok:'Open Anyway'}}));
const pine={name:'pine-metrics',user:'ops@192.0.2.40',ms:31,scanned:'5 s ago',tunnels:[R('L','localhost:9090',9090,'prometheus',{saved:true,auto:true})],server:[P(22,'sshd','0.0.0.0'),P(5432,'postgres','127.0.0.1'),P(9090,'prometheus','127.0.0.1',{at:'localhost:9090'}),P(9093,'alertmanager','127.0.0.1')],mac:plain};
const fTun={warn:true,text:'Port 5432 on this Mac is used by the tunnel to atlas-staging. 15432 is free.',label:'Local port',value:15432,ok:'Forward'},fApp={warn:true,text:'Port 8080 on this Mac is used by java. 18080 is free.',label:'Local port',value:18080,ok:'Forward'},fLow={warn:true,text:'Ports below 1024 need an administrator on this Mac. 8081 is free.',label:'Local port',value:8081,ok:'Forward'};
duo('StatePortTakenByTunnel','Local port used by another tunnel',det(pine,{at:5432,form:fTun}));
duo('StatePortTaken','Local port used by a program',det(H({server:h.server.slice(5)}),{at:8080,form:fApp,count:14}));
duo('StatePortLow','Local port below 1024',det(h,{at:80,form:fLow}));
duo('StateReconnecting','Tunnels reconnecting',det(H({state:'reconnecting',tunnels:h.tunnels.map(t=>({...t,st:'reconnecting'}))}),{noCount:true,list:W(M.back)}));
duo('StateDisconnected','Dropped, automatic reconnect off',det(H({state:'lost',tunnels:h.tunnels.map(t=>({...t,st:'lost',auto:false}))}),{noCount:true,list:W(M.lost,c=>B(c,'Reconnect'))}),'states','problem');
const macWith=(m)=>h.mac.map(p=>p.port in m?{...p,access:m[p.port]||undefined,srv:p.port}:p);

const pub='atlas-staging would open port 4000 to anyone. Nothing is open yet.',uns='The scan cannot tell who could connect to port 4000 on atlas-staging. It may be open to anyone. Nothing is open yet.';
const named=(m,l)=>l.map(p=>p.port in m?{...p,proc:m[p.port]}:p);
const rP=H({tunnels:[R('R',3000,3000,'node',{st:'probing'})],mac:macWith({3000:'probing'})}),
 rH=H({tunnels:[R('R',3000,3000,'node',{st:'held',saved:true,auto:true}),R('R',4000,4000,'python3',{st:'held',unsure:true,auto:true,saved:true})],mac:macWith({3000:'closed',4000:'closed'})}),
 rL=H({tunnels:[R('R',3000,3000,'node',{st:'closed'})],mac:macWith({3000:'closed'})}),rK=H({tunnels:[R('R',3000,3000,'node',{acc:'kept'})]}),
 rR=H({tunnels:[R('R',3000,3100,'node',{st:'inuse',by:'grafana'}),R('R',4000,4001,'python3',{st:'inuse'}),R('R',8025,25,'mailpit',{st:'low'})],mac:macWith({3000:''})}),rD=H({tunnels:[R('R',3000,3000,'node',{st:'disabled'})],mac:macWith({3000:''})}),
 rC=H({tunnels:[R('R',4000,4000,'python3',{acc:'unknown'})],mac:macWith({3000:'',4000:'unknown'})}),
 rN=H({tunnels:[R('R',4000,4000,'ruby',{st:'changed',was:'python3'}),R('R',3000,3000,'deno',{was:'node'})],mac:named({3000:'deno',4000:'ruby'},macWith({4000:'closed'}))}),
 pS=H({tunnels:[R('R',4000,4000,'python3',{st:'stopped',acc:'anyone'}),R('L','localhost:6379',6379,'redis-server',{st:'stopped'}),R('R',3000,3000,'node',{st:'stopped'})],server:h.server.filter(p=>p.port!=6379).map(p=>p.port==5432?{...p,at:undefined}:p),mac:h.mac.filter(p=>![3000,4000].includes(p.port))});
const mac={tab:'mac'};
duo('ReverseChecking','Expose: checking first, nothing open yet',det(rP,mac));
duo('ProbeWouldOpen','Asked for server only, the server would open it to anyone',det(h,{...mac,at:4000,form:{danger:true,warn:true,text:pub,ok:'Open to Anyone'}}));
duo('ProbeUnsure','The scan cannot tell who could connect',det(h,{...mac,at:4000,form:{danger:true,warn:true,text:uns,ok:'Open Anyway'}}));
duo('ReverseHeld','After a reconnect: stays closed until the user chooses',det(rH,mac),'states','problem');
duo('ReverseClosed','Rare: opened to anyone after all, closed at once',det(rL,mac),'states','problem');
duo('ReverseKept','Asked for anyone, server kept it server only',det(rK,mac));
duo('ReverseRefused','Reverse forward refused: port in use, below 1024',det(rR,mac),'states','problem');
duo('ReverseDisabled','Reverse forward refused: turned off on the server',det(rD,mac),'states','problem');
duo('ReverseNotConfirmed','Opened anyway, not confirmed who can connect',det(rC,mac),'states','problem');
duo('ProgramStopped','The program behind a tunnel stopped',det(pS,{}),'states','problem');
duo('ProgramChanged','Another program now uses the exposed port',det(rN,mac),'states','problem');
duo('TunnelsProblems','Tunnels, problems first',t=>V.tunnels(t,badTunnels),'states','problem');
duo('TunnelsMenu','Tunnels, menu on a saved tunnel',t=>V.tunnels(t,allTunnels,{open:allTunnels[3]}));
duo('TunnelsEmpty','Tunnels, none yet',t=>V.tunnels(t,[]),'states','idle');

/* 3. windows */
const FP='SHA256:q7VxN2mPzR4tYb8KcLw0HsJd5fGa1eUo9iXn3vTyMkE',FP2='SHA256:Zt3GkW8rBn6QpDe1YhCu4sLx7oVaMj2iTf9wKbR5NcA';
const winB=(f,title,o,hh)=>add(f,V.doc({title,w:1040,h:hh,body:['light','dark'].map(t=>V.win(t,{title,...o},hh)).join('\n'),used:['light','dark']}),{...place('windows',1040,hh,3),w:1040,h:hh,title:o.name??title,page:'windows'});
const p=t=>`<p style="margin: 0; text-wrap: pretty">${t}</p>`;
const small=(a,t)=>`<p style="margin: 0; font-size: 12px; color: ${a.c.sub}; text-wrap: pretty">${t}</p>`;
winB('WinPassphrase','Enter the passphrase for your key',{name:'Key passphrase, only for ssh’s own question',body:a=>p('Your key ~/.ssh/id_ed25519 is locked. ssh on this Mac needs its passphrase to log in to atlas-staging.')+a.field({id:'pp',label:'Passphrase'})+small(a,'Used once and not saved.'),btns:a=>a.btn('Cancel')+a.btn('Unlock',true)},400);
const says=(f,name,text,err)=>winB(f,'Log in to atlas-staging as deploy',{name,body:a=>`<div style="display: flex; flex-direction: column; gap: 4px"><span>The server says:</span><p style="margin: 0; padding: 7px 10px; border-left: 3px solid ${a.c.ctlLine}; background: ${a.c.seg}; ${a.mono}">${a.esc(text)}</p></div>`+a.field({id:'ans',label:'Your answer',error:err})+small(a,'This question comes from atlas-staging, so never answer with the passphrase of a key. Your answer is used once and not saved.'),btns:a=>a.btn('Cancel')+a.btn('Send',true)},400);
says('WinPassword','Password, after a wrong try','Password:','The server did not accept that. Try again.');
says('WinCode','2FA code','Verification code:');
says('WinServerImitates','A server that imitates the passphrase question','Enter passphrase for key ‘/Users/deploy/.ssh/id_ed25519’:');
winB('WinNewHost','Is this really atlas-staging?',{name:'First connection, confirm host key',body:a=>p('This Mac has not connected to 192.0.2.17 before. Compare this fingerprint with one from the person who runs the server.')+a.code('ED25519 fingerprint',FP)+p('If you trust it, it is saved in ~/.ssh/known_hosts and you are not asked again.'),btns:a=>a.btn('Cancel')+a.btn('Trust and Connect')},440);
const keyWin=(f,name,host,saved,now,cmd)=>winB(f,`The host key of ${host} changed`,{name,warn:true,body:a=>p('Forward Port did not connect. The server may have been reinstalled, or someone may be intercepting the connection.')+a.code('Saved fingerprint',saved)+a.code('Fingerprint now',now)+p('Ask the person who runs the server. If the change is expected, remove the old key in Terminal, then connect again:')+a.code('Command',cmd),btns:a=>a.btn('Copy Command')+a.btn('Close',true)},560);
const kPort='ssh-keygen -R "[203.0.113.5]:2222"';
keyWin('WinKeyChanged','Host key changed, blocked','atlas-staging',FP,FP2,'ssh-keygen -R 192.0.2.17');
keyWin('WinKeyChangedPort','Host key changed, host on port 2222','edge-gate',FP2,FP,kPort);
const quitB=a=>a.btn('Cancel')+a.btn('Keep Running')+a.btn('Stop Tunnels and Quit',true),quitT='3 tunnels go to atlas-staging and 1 to pine-metrics. If you keep them running, no menu bar icon shows them. The terminal version still does.';
winB('WinQuit','Quit Forward Port with 4 tunnels running?',{name:'Quit with tunnels running',body:a=>p(quitT),btns:quitB},400);
winB('WinQuitOpen','Quit Forward Port with 4 tunnels running?',{name:'Quit with a port open to anyone',warn:true,body:a=>p('<strong style="font-weight: 600">Port 3000 on atlas-staging is open to anyone who can reach it.</strong>')+p(quitT),btns:quitB},400);
winB('WinAddHost','Add a host',{name:'Add Host',body:a=>{const row=x=>`<div style="display: flex; gap: 10px">${x}</div>`,o={type:'text'};return p('It is saved in Forward Port only. Your ~/.ssh/config is not changed.')+a.field({...o,id:'hn',label:'Name in the list',value:'spruce-api'})+row(a.field({...o,id:'ha',label:'Address',value:'203.0.113.24',st:'flex: 1; min-width: 0'})+a.field({...o,id:'hp',label:'Port',value:'22',st:'flex: none; width: 64px'}))+a.field({...o,id:'hu',label:'User',value:'deploy'})+a.field({...o,id:'hk',label:'Key file (optional)',ph:'Your usual keys'})+a.field({...o,id:'hj',label:'Connect through (optional)',ph:'Name of another host'})},btns:a=>a.btn('Cancel')+a.btn('Add Host',true)},560);
winB('WinSettings','Settings',{name:'Settings',bar:'Settings',body:a=>`<label for="scan" style="display: flex; align-items: center; justify-content: space-between; gap: 12px">Scan for ports<button aria-label="Scan for ports every 10 seconds" style="height: 24px; padding: 0 8px; border: 1px solid ${a.c.ctlLine}; border-radius: 5px; background: ${a.c.ctl}; display: flex; align-items: center; gap: 6px">Every 10 seconds${a.down}</button></label>`.replace('<label for="scan"','<div').replace('</label>','</div>')+a.chk('Open Forward Port at login',true,'Saved tunnels marked “Start at Login” start with it.')+a.chk('Reconnect dropped tunnels',true,'Used for new tunnels. A saved tunnel can have its own setting.')
 +`<div style="display: flex; flex-direction: column; gap: 6px; padding-top: 12px; border-top: 1px solid ${a.c.line}"><h2 style="margin: 0; font-size: 13px; font-weight: 600">Hidden hosts</h2>${['code-forge','old-forge'].map(n=>`<div style="display: flex; align-items: center; justify-content: space-between; height: 28px"><span>${n}</span>${a.btn('Show Again')}</div>`).join('')}</div>`},440);
add('MenuBarIcons',V.doc({title:'Menu bar icon',w:1040,h:260,body:['light','dark'].map(V.icons).join('\n'),used:['light','dark']}),{...place('windows',1040,260,3),w:1040,h:260,title:'Menu bar icon: idle, active, needs a look',page:'windows'});

/* 4. TUI */
const tui=(f,title,g,page,cols,pal='dark')=>{const r=T.tuiPage(g,pal,title,font);add(f,r.html,{...place(page,r.w,r.h,cols),w:r.w,h:r.h,title,page});txt.push('## '+title+'\n'+g.text())};
const mv=['up/down','move'],F=['/','filter'],Rs=['r','rescan'],Tb=['tab','next pane'],L12=['1 2','port lists'],Tt=['t','all tunnels'],He=['?','help'],Q=['q','quit, tunnels stay'],Se=[',','settings'];
const tail=[F,Rs,Tb,L12,Tt,He,Q],tunK=[['x','stop'],['s','save'],['c','copy address'],['o','open in browser']];
const K={fwd:[mv,['enter','forward'],['p','pick local port'],...tail],exp:[mv,['enter','expose, server only'],['e','open to anyone'],['p','pick server port'],...tail],has:[mv,...tunK,...tail],hasR:[mv,...tunK.slice(0,3),...tail],none:tail,
 tun:[mv,['x','stop'],['s','unsave'],['c','copy address'],['o','open in browser'],['a','auto reconnect'],...tail.slice(2)],
 hosts:[mv,['enter','open'],F,['a','add host'],['d','disconnect'],['h','hide host'],Se,Tb,Tt,He,Q],hostsN:[mv,['enter','open'],F,['a','add host'],Se,Tt,He,Q]};
const back=['esc','hosts'];
// The host pane must agree with the host shown beside it.
const sync=(d,o)=>{const live=!['unreachable','login','blocked','elsewhere'].includes(o.state),mark=o.tunnels.some(D.needsLook),s={login:['! waiting','yellow'],elsewhere:['waiting','fg'],blocked:['! blocked','red']}[o.state],drop={lost:{lost:true},needslogin:{login:true}}[o.state];
 const put=(l,add)=>{const i=l.findIndex(q=>q.name==o.name),row={...(l[i]??{name:o.name,user:o.user}),n:o.tunnels.length,...drop,...(s?{s}:{}),...(mark?{mark:true}:{})};return i>=0?(add?l.with(i,row):l.filter((_,k)=>k!=i)):add?(live?[...l,row]:[row,...l]):l};
 if(o.state=='unreachable')return d;return live?{connected:put(d.connected,true),others:put(d.others,false)}:{connected:put(d.connected,false),others:put(d.others,true)}};
const sv=(ks,t)=>ks.map(k=>k[0]=='s'&&t.saved?['s','unsave']:k);
const wide=(d0,o,p,ks,ho={})=>{const d=sync(d0,o),g=T.make(80),kr=T.keyRows(ks,80),b=24-kr.length;T.hosts(g,0,28,b,d,{cur:o.name,...ho});T.detail(g,28,52,b,o,{focus:'ports',...p});T.drawKeys(g,kr);return g};
const nar=(w,o,p,ks)=>{const g=T.make(w),kr=T.keyRows(p.dlg?[]:[...ks,back].filter(k=>k!==Q).concat([['q','quit']]),w);T.detail(g,0,w,24-kr.length,o,{focus:'ports',back:true,...p});T.drawKeys(g,kr);return g};
const narH=(w,d,cur,ho={},ks=K.hostsN)=>{const g=T.make(w),kr=T.keyRows(ks,w);T.hosts(g,0,w,24-kr.length,d,{cur,focus:true,...ho});T.drawKeys(g,kr);return g};
const tl=(w,l,p,ks)=>{const g=T.make(w),kr=T.keyRows(ks,w);T.tunnels(g,w,24-kr.length,l,p);T.drawKeys(g,kr);return g};
const ask=[['e','open to anyone'],['x','keep closed']];
const tKs=t=>[mv,...(D.isAsking(t)?ask:[['x','stop']]),['s',t.saved?'unsave':'save'],...(D.isAsking(t)?[]:[['c','copy address']]),...(t.dir=='L'?[['o','open in browser']]:[]),...(t.saved?[['a','auto reconnect']]:[]),['f','pick host'],F,back,['Q','stop all and quit'],He,Q];
const over=(mk,d)=>{const g=mk([]);T.dialog(g,d);return g};
const Wd=(d,o,p)=>ks=>wide(d,o,p,ks);
const m=wide(demo,h,{sel:8},K.fwd),dgL={x:29,w:50,r:8};
const anyD=(x)=>({title:'! Open port 4000 to anyone?',lines:['Anyone who can reach atlas-staging will be able to connect to port 4000 on this machine.',''],ks:[['enter','cancel'],['s','server only'],['y','open to anyone']],...x});
tui('TuiMain','80x24, server ports',m,'tui',3);
tui('TuiMachine','80x24, this machine’s ports',wide(demo,h,{tab:'mac',sel:1},K.exp),'tui',3);
tui('TuiConfirm','80x24, warning before opening to anyone',over(Wd(demo,h,{tab:'mac',sel:1}),anyD(dgL)),'tui',3);
tui('TuiPortForwarded','80x24, a forwarded port selected',wide(demo,h,{sel:5},sv(K.has,h.tunnels[0])),'tui',3);
tui('TuiTunnelPane','80x24, tunnels pane focused, saved tunnel',wide(demo,h,{focus:'tunnels',tsel:0,sel:5},K.tun),'tui',3);
{const g=T.make(80),kr=T.keyRows(K.hosts,80);T.hosts(g,0,28,24-kr.length,demo,{cur:h.name,focus:true});T.detail(g,28,52,24-kr.length,h,{sel:-1});T.drawKeys(g,kr);tui('TuiHostsPane','80x24, hosts pane focused',g,'tui',3)}
tui('TuiChoosePort','80x24, choosing the local port',over(Wd(demo,h,{sel:3}),{...dgL,f:'cyan',title:'Forward grafana',lines:['Choose the port it gets on this machine.','',{field:'Local port',value:'3100',w:9},''],ks:[['enter','forward'],['esc','cancel']]}),'tui',3);
tui('TuiChooseServerPort','80x24, choosing the server port',over(Wd(demo,h,{tab:'mac',sel:1}),{...dgL,f:'cyan',title:'Expose python3',lines:['Choose the port it gets on atlas-staging, for the server only. If the server would open it to anyone, you are asked first.','',{field:'Server port',value:'4000',w:9},''],ks:[['enter','expose'],['esc','cancel']]}),'tui',3);
tui('TuiTunnels','80x24, all tunnels',tl(80,allTunnels,{sel:0},tKs(allTunnels[0])),'tui',3);
tui('TuiSettings','80x24, settings',over(Wd(demo,h,{sel:8}),{w:58,r:4,f:'cyan',title:'Settings',lines:[{raw:'> Scan for ports               every 10 seconds',b:'> Scan for ports               every 10 seconds'},'  ',{raw:'  Reconnect dropped tunnels                  yes'},{raw:'  Hidden hosts                                 2'},''],ks:[mv,['enter','change'],['esc','close']]}),'tui',3);
tui('TuiQuit','80x24, stop all and quit',over(ks=>tl(80,allTunnels,{sel:0},ks),{w:58,title:'! Stop 4 tunnels and quit?',lines:['3 tunnels go to atlas-staging and 1 to pine-metrics. To leave them running, quit with q instead.',''],ks:[['y','stop all and quit'],['q','quit, tunnels stay'],['esc','cancel']]}),'tui',3);
tui('TuiNoColor','80x24 with NO_COLOR',m,'tui',3,'mono');
tui('TuiLight','80x24, light terminal',m,'tui',3,'light');newRow('tui');
tui('TuiNarrowHosts','60x24, hosts',narH(60,demo,h.name),'tui',5);
tui('TuiNarrowHost','60x24, one host',nar(60,h,{sel:8},K.fwd.filter(k=>k!==L12)),'tui',5);
tui('TuiNarrowMachine','60x24, this machine’s ports',nar(60,h,{tab:'mac',sel:1},K.exp),'tui',5);
tui('TuiNarrowConfirm','60x24, warning before opening to anyone',over(ks=>nar(60,h,{tab:'mac',sel:1,dlg:1},[]),anyD({w:58,r:8})),'tui',5);
tui('TuiNarrowTunnels','60x24, all tunnels',tl(60,allTunnels,{sel:0},tKs(allTunnels[0])),'tui',5);newRow('tui');
tui('TuiTinyHosts','40x24, hosts',narH(40,demo,h.name),'tui',6);
tui('TuiTinyHost','40x24, one host',nar(40,h,{sel:4},[mv,['enter','forward'],['p','pick port'],F,Rs,Tb,L12,Tt,He]),'tui',6);
tui('TuiTinyMachine','40x24, this machine’s ports',nar(40,h,{tab:'mac',sel:1},[mv,['enter','expose'],['e','to anyone'],['p','pick port'],F,Tb,L12,Tt,He]),'tui',6);
tui('TuiTinyConfirm','40x24, warning before opening to anyone',over(()=>nar(40,h,{tab:'mac',sel:1,dlg:1},[]),anyD({w:38,r:7})),'tui',6);
tui('TuiTinyTunnels','40x24, all tunnels, one open to anyone',tl(40,badTunnels,{sel:0},[mv,...ask,['s','unsave'],F,back,He,['q','quit']]),'tui',6);
{const g=T.make(34);T.wrap('Terminal too narrow',30).forEach((l,i)=>g.put(8+i,2,l,'fg',{b:true}));T.wrap('This one is 34 columns wide. Make it 40 or wider. Your tunnels keep running.',30).forEach((l,i)=>g.put(10+i,2,l));T.drawKeys(g,T.keyRows([['q','quit, tunnels stay']],34));tui('TuiTooNarrow','34x24, too narrow',g,'tui',6)}
{const g=T.make(80,10);g.put(3,2,'Terminal too short','fg',{b:true});g.put(5,2,'This one is 10 rows tall. Make it 12 or taller. Your tunnels keep running.');T.drawKeys(g,T.keyRows([['q','quit, tunnels stay']],80));tui('TuiTooShort','80x10, too short',g,'tui',6)}
newRow('tui');
{const sh=(o,p,ks)=>{if(T.keyRows(ks,80).length>1)throw Error('short: keys need one row');const g=T.make(80,12);T.hosts(g,0,28,11,sync(demo,o),{cur:o.name});T.detail(g,28,52,11,o,{focus:'ports',short:true,...p});T.drawKeys(g,T.keyRows(ks,80));return g};
tui('TuiShort','80x12, the lowest height',sh(H({tunnels:[{...h.tunnels[2],acc:'anyone'},...h.tunnels.slice(0,2)]}),{sel:3},[mv,['enter','forward'],F,Tt,He,['q','quit']]),'tui',4)}
const HK={all:['Everywhere',[['up/down','move'],['tab','next pane'],['/','filter'],['r','scan again'],['t','all tunnels'],[',','settings'],['?','this help'],['esc','back'],['q','quit, tunnels stay'],['Q','stop all and quit']]],hosts:['Hosts',[['enter','open'],['a','add host'],['d','disconnect'],['h','hide host']]],srv:['1 Server ports',[['enter','forward'],['p','pick local port']]],
 mac:['2 This machine',[['enter','expose, server only'],['e','open to anyone, asks first'],['p','pick server port'],['v','show system ports']]],tun:['Tunnels',[['x','stop'],['s','save or unsave'],['a','auto reconnect'],['c','copy address'],['o','open in browser'],['f','pick host']]],marks:['Marks',[['!','needs a look'],['*','the pane in use'],['->','the program is on the server'],['<-','the program is here']]]};
const hp=(w,cols)=>{const g=T.make(w),kr=T.keyRows([mv,['esc','close']],w);T.help(g,w,24-kr.length,cols);T.drawKeys(g,kr);return g};
tui('TuiHelp','80x24, help',hp(80,[[HK.all,HK.srv,HK.marks],[HK.hosts,HK.mac,HK.tun]]),'tui',4);
tui('TuiHelpTiny','40x24, help',hp(40,[[HK.all,HK.hosts,HK.srv,HK.mac,HK.tun,HK.marks]]),'tui',4);
const af=(l,v,w=30)=>({field:l.padEnd(18),value:v,w});
tui('TuiAddHost','80x24, add host',over(ks=>narH(80,demo,h.name,{},ks),{w:58,r:4,f:'cyan',title:'Add a host',lines:['It is saved in Forward Port only. Your ~/.ssh/config is not changed.','',af('> Name in the list','spruce-api'),af('  Address','203.0.113.24'),af('  Port','22',8),af('  User','deploy'),af('  Key file','' ),af('  Connect through',''),'  Key file and Connect through may stay empty.',''],ks:[['tab','next field'],['enter','add host'],['esc','cancel']]}),'tui',4);

/* 5. TUI states */
const S=(f,title,g,pal)=>tui(f,title,g,'tuistates',4,pal);const q=s=>({title:s.title.replaceAll('“','"').replaceAll('”','"').replaceAll('’',"'").replaceAll('this Mac','this machine'),text:s.text.replaceAll('“','"').replaceAll('”','"').replaceAll('’',"'").replaceAll('this Mac','this machine')});
const G=(o,p,ks,d=demo,ho)=>wide(d,o,p,ks,ho);
const dNo={connected:[],others:[]};
S('TuiStateHostsProblem','Hosts with a tunnel that needs a look',G(H({tunnels:[{...h.tunnels[2],acc:'anyone'},...h.tunnels.slice(0,2)],mac:macWith({3000:'anyone'})}),{tab:'mac',sel:0},K.hasR,badHosts));
S('TuiStateNetworkChanged','After sleep or a network change',G(H({state:'reconnecting',tunnels:h.tunnels.map(t=>({...t,st:'reconnecting'}))}),{noCount:true,banner:reText,list:q(M.back)},[Tb,Tt,He,Q],re));
S('TuiStateDisconnected','Dropped, automatic reconnect off',G(H({state:'lost',tunnels:h.tunnels.map(t=>({...t,st:'lost',auto:false}))}),{noCount:true,list:q(M.lost)},[['enter','reconnect'],Tb,Tt,He,Q]));
S('TuiStateNeedsLogin','Needs login after a failed reconnect',G(H({state:'needslogin',tunnels:h.tunnels.map(t=>({...t,st:'lost'}))}),{noCount:true,list:q(M.needs)},[['enter','log in'],Tb,Tt,He,Q]));
S('TuiStateLoginElsewhere','Login open in the menu bar app',G(H({state:'elsewhere',tunnels:[]}),{msg:q(M.elsewhereT)},[Tb,Tt,He,Q]));
S('TuiStateNoLocalNetwork','macOS blocks the local network',(()=>{const ks=[mv,['enter','open'],['o','open System Settings'],F,['a','add host'],He,Q],g=T.make(80),kr=T.keyRows(ks,80);T.hosts(g,0,80,24-kr.length,{connected:[],others:[...lan,...demo.others.slice(0,4)]},{cur:'studio-nas',focus:true,banner:'macOS may be blocking the local network for Forward Port. 3 hosts could not be checked. Allow it in System Settings, Privacy & Security, Local Network.'});T.drawKeys(g,kr);return g})());
S('TuiStateNoHosts','No hosts',narH(80,dNo,'',{msg:q(M.noHosts)},[['a','add host'],Se,He,Q]));
S('TuiStateHostsNoMatch','Host filter with no match',narH(80,dNo,'',{query:'larch',count:9,msg:q(M.noHostMatch)},[['esc','clear filter'],He,Q]));
S('TuiStateUnreachable','Host unreachable',G(oldH,{msg:q(M.unreachable)},[['r','try again'],['h','hide host'],Tb,Tt,He,Q]));
S('TuiStateScanning','Scanning',G(H(bare),{scanning:true,list:q(M.scanning)},[Tb,L12,Tt,He,Q]));
S('TuiStateNoPorts','No ports on the server',G(cedar,{list:q(M.noPorts)},[Rs,Tb,L12,Tt,He,Q]));
S('TuiStateNoMachinePorts','No ports on this machine',G({...cedar,mac:[]},{tab:'mac',list:q(M.noMacPorts)},[Rs,Tb,L12,Tt,He,Q]));
S('TuiStateNoMatch','Port filter with no match',G(h,{query:'mysql',list:q(M.noMatch)},[['esc','clear filter'],Rs,Tb,Tt,He,Q]));
S('TuiStateUnknownProgram','Programs the login cannot see',G(unk,{sel:5},K.fwd));
S('TuiStateNoShell','Host with no shell',G(git,{msg:q(M.noShell)},[['h','hide host'],Tb,Tt,He,Q]));
S('TuiStateNoScanTool','Host with no scan tool',G(cedar,{noCount:true,list:q(M.noTool)},[['p','forward a port by number'],['h','hide host'],Tb,L12,Tt,He,Q]));
S('TuiForwardByNumber','No scan tool: forward a port by number',over(Wd(demo,cedar,{noCount:true,list:q(M.noTool)}),{...dgL,r:7,f:'cyan',title:'Forward a port by number',lines:['cedar-build cannot be scanned, so type the number of the port you want.','',{field:'> Port on the server   ',value:'5432',w:9},{field:'  Port on this machine ',value:'5432',w:9},''],ks:[['tab','next field'],['enter','forward'],['esc','cancel']]}));
const pd=(o,p,title,text,y,r=8)=>over(Wd(demo,o,{tab:'mac',sel:1,...p}),{...dgL,r,title,lines:[text,''],ks:[['enter','cancel'],['y',y]]});
S('TuiExposeNoScanTool','No scan tool: exposing always asks first',pd(cedar,{noCount:true},'! Port 4000 may be open to anyone',noScan,'open anyway'));
S('TuiProbeWouldOpen','Asked for server only, the server would open it to anyone',pd(h,{},'! Port 4000 would be open to anyone',pub,'open to anyone'));
S('TuiProbeUnsure','The scan cannot tell who could connect',pd(h,{},'! Port 4000 may be open to anyone',uns,'open anyway'));
const pf=(o,sel,title,text,val)=>over(Wd(demo,o,{sel}),{...dgL,r:7,title,lines:[text,'',{field:'Local port',value:val,w:9},''],ks:[['enter','forward'],['esc','cancel']]});
S('TuiStatePortTakenByTunnel','Local port used by another tunnel',pf(pine,1,'! Port 5432 is taken','Port 5432 on this machine is used by the tunnel to atlas-staging. 15432 is free.','15432'));
S('TuiStatePortTaken','Local port used by a program',pf(h,8,'! Port 8080 is taken','Port 8080 on this machine is used by java. 18080 is free.','18080'));
S('TuiStatePortLow','Local port below 1024',pf(h,1,'! Port 80 needs an administrator','Ports below 1024 need an administrator on this machine. 8081 is free.','8081'));
const rv=(o,ks=K.hasR,p={})=>G(o,{tab:'mac',sel:0,notes:true,...p},ks);
S('TuiReverseChecking','Expose: checking first, nothing open yet',rv(rP,[mv,['x','cancel'],...tail]));
const askK=[mv,...ask,['s','unsave'],Tb,Tt,He,Q],onT={focus:'tunnels',tsel:0,sel:-1};
S('TuiReverseHeld','After a reconnect: stays closed until the user chooses',rv(rH,askK,onT));
S('TuiReverseClosed','Rare: opened to anyone after all, closed at once',rv(rL,askK.map(k=>k[1]=='unsave'?['s','save']:k),onT));
S('TuiReverseKept','Asked for anyone, server kept it server only',rv(rK));
S('TuiReverseRefused','Reverse forward refused: port in use, below 1024',rv(rR,[mv,['enter','retry'],['p','pick server port'],['x','remove'],Tb,Tt,He,Q],{focus:'tunnels',tsel:0}));
S('TuiReverseDisabled','Reverse forward refused: turned off on the server',rv(rD,[mv,['enter','retry'],['x','remove'],Tb,Tt,He,Q],{focus:'tunnels',tsel:0}));
S('TuiReverseNotConfirmed','Opened anyway, not confirmed who can connect',rv(rC,K.hasR,{sel:1}));
S('TuiProgramChanged','Another program now uses the exposed port',rv(rN,askK.map(k=>k[1]=='unsave'?['s','save']:k),onT));
S('TuiProgramStopped','The program behind a tunnel stopped',G(pS,{focus:'tunnels',tsel:0,sel:-1},K.hasR));
S('TuiTunnelsProblems','All tunnels, problems first',tl(80,badTunnels,{sel:0},tKs(badTunnels[0])));
S('TuiTunnelsProblemsNoColor','All tunnels, problems first, NO_COLOR',tl(80,badTunnels,{sel:0},tKs(badTunnels[0])),'mono');
S('TuiTunnelsEmpty','All tunnels, none yet',tl(80,[],{},[back,He,['q','quit']]));
const lg=(d,o)=>over(Wd(demo,H({state:'login',tunnels:[],...o}),{msg:q(M.login)}),{w:64,...d});
S('TuiPassphrase','Key passphrase, only for ssh\'s own question',lg({f:'cyan',title:'Enter the passphrase for your key',lines:['Your key ~/.ssh/id_ed25519 is locked. ssh on this machine needs its passphrase to log in to atlas-staging.','',{field:'Passphrase',value:'',w:32},'Nothing shows while you type. Used once and not saved.',''],ks:[['enter','unlock'],['esc','cancel']]}));
const ts=(f,name,text,err)=>S(f,name,lg({f:'cyan',title:'Log in to atlas-staging as deploy',lines:['The server says:',{b:text},'',{field:'Your answer',value:'',w:32},...(err?[{b:'! '+err,f:'red'}]:[]),'Nothing shows while you type. Used once and not saved.','','This question comes from atlas-staging, so never answer with the passphrase of a key.',''],ks:[['enter','send'],['esc','cancel']]}));
ts('TuiPassword','Password, after a wrong try','"Password:"','The server did not accept that. Try again.');
ts('TuiCode','2FA code','"Verification code:"');
ts('TuiServerImitates','A server that imitates the passphrase question','"Enter passphrase for key \'/home/deploy/.ssh/id_ed25519\':"');
S('TuiNewHost','First connection, confirm host key',lg({title:'Is this really atlas-staging?',lines:['This machine has not connected to 192.0.2.17 before. Compare this fingerprint with one from the person who runs the server.','','ED25519 fingerprint',{b:FP},'','If you trust it, it is saved in ~/.ssh/known_hosts.',''],ks:[['y','trust and connect'],['esc','cancel']]}));
const kc=(w,host='atlas-staging',a=FP,z=FP2,cmd='ssh-keygen -R 192.0.2.17')=>({w,title:`! The host key of ${host} changed`,lines:['Not connected. The server may have been reinstalled, or someone may be intercepting the connection.','','Saved fingerprint',{b:a},'Fingerprint now',{b:z},'','Ask the person who runs the server. If the change is expected, remove the old key, then connect again:',{b:cmd},''],ks:[['c','copy command'],['esc','close']]});
S('TuiKeyChanged','Host key changed, blocked',over(Wd(demo,H({state:'blocked',tunnels:[]}),{msg:q(M.blocked)}),kc(64)));
S('TuiKeyChangedPort','Host key changed, host on port 2222',over(Wd(demo,{name:'edge-gate',user:'jump@203.0.113.5:2222',state:'blocked',tunnels:[],server:[],mac:[]},{msg:q({...M.blocked,title:'The host key of edge-gate changed'})}),kc(64,'edge-gate',FP2,FP,kPort)));
S('TuiKeyChangedTiny','40x24, host key changed',over(()=>nar(40,H({state:'blocked',tunnels:[]}),{msg:q(M.blocked),dlg:1},[]),{...kc(40),r:1,title:'! Host key changed'}));

/* 6. worst-case data */
const wS=(f,t,title,b,i,ic)=>solo(f,t,title,b,i*540,0,'worst',{icon:ic});
wS('WorstHostList','light','60 hosts, long aliases',V.hostList('light',worst,{tunnels:{text:'1 needs a look',warn:true}}),0,'problem');
wS('WorstServerPorts','dark','200 ports, 12 tunnels',V.hostDetail('dark',worst.host),1,'problem');
wS('WorstMacPorts','light','No tunnels, long program names',V.hostDetail('light',worst.bare,{tab:'mac'}),2,'idle');
wS('WorstMacOpen','dark','A port open to anyone',V.hostDetail('dark',worst.host,{tab:'mac'}),3,'problem');
wS('WorstTunnels','light','14 tunnels, same port from two hosts',V.tunnels('light',worst.all),4,'problem');
wS('TunnelsHost','dark','Show All: tunnels of one host',V.tunnels('dark',worst.all.filter(t=>t.host==worst.host.name),{scope:worst.host.name}),5,'problem');
const wL={...worst.host,tunnels:[{...worst.host.tunnels[0],st:'held'}],mac:worst.host.mac.map(p=>p.access?{...p,access:'closed'}:p)};
wS('WorstReverseHeld','light','Long alias in a warning',V.hostDetail('light',wL,{tab:'mac'}),6,'problem');
pos.worst={x:0,y:820,n:0,rh:0};
const X=(f,t,g)=>tui(f,t,g,'worst',4);
X('WorstTui','80x24, 60 hosts and 200 ports',wide(worst,worst.host,{sel:4},K.has));
X('WorstTuiNarrow','60x24, 200 ports, scrolled',nar(60,worst.host,{sel:104,first:98},K.fwd.filter(k=>k!==L12)));
X('WorstTuiEmpty','80x24, no tunnels, no local ports',wide({...worst,connected:worst.connected.slice(2)},{...worst.bare,mac:[]},{tab:'mac'},K.none));
X('WorstTuiOpen','80x24, a port open to anyone',wide(worst,worst.host,{tab:'mac',sel:2},K.hasR));
X('WorstTuiTunnels','80x24, 14 tunnels',tl(80,worst.all,{sel:0},tKs(worst.all[0])));
X('WorstTuiTiny','40x24, 200 ports',nar(40,worst.host,{sel:4},[mv,['x','stop'],['s','save'],F,Tb,L12,Tt,He]));
X('WorstTuiReverseHeld','80x24, long alias in a warning',wide(worst,wL,{tab:'mac',sel:2,notes:true},[mv,...ask,['s','save'],...tail]));
X('WorstTuiTunnelsHost','80x24, tunnels of one host',(()=>{const l=worst.all.filter(t=>t.host==worst.host.name);return tl(80,l,{sel:0,scope:worst.host.name},tKs(l[0]))})());

const notes={dir:{x:0,y:-560,w:400,page:'popover',text:'This machine is always on the left and the server on the right, in both shells. The arrow points at the program that answers, so -L and -R read the same way.'}};
fs.writeFileSync(out+'canvas.json',JSON.stringify({v:3,createdOnFiles:JSON.parse(fs.readFileSync('created.json')),title:'Forward Port App',launch:{view:'canvas',page:'popover'},pages:[['popover','Menu bar popover'],['states','Popover states'],['windows','Windows and menu bar icon'],['tui','TUI'],['tuistates','TUI states'],['worst','Worst-case data']].map(([id,name])=>({id,name})),boards,order,notes,designSystems:[]},null,1));
fs.writeFileSync('tui.txt',txt.join('\n\n'));
/* checks */
for(const f of order){const s=fs.readFileSync(out+f,'utf8');for(const m of s.matchAll(/href="([\w]+\.dc\.html)"/g))if(!boards[m[1]])throw Error(`${f} links to missing ${m[1]}`);if(/undefined|\[object|NaN|\u2014/.test(s))throw Error('bad text in '+f+': '+s.match(/.{40}(undefined|\[object|NaN|\u2014).{20}/)?.[0]);const ids=[...s.matchAll(/ id="([^"]+)"/g)].map(m=>m[1]);if(new Set(ids).size!=ids.length)throw Error('id twice in '+f)}
const lum=x=>{const v=[1,3,5].map(i=>parseInt(x.slice(i,i+2),16)/255).map(c=>c<=.03928?c/12.92:((c+.055)/1.055)**2.4);return .2126*v[0]+.7152*v[1]+.0722*v[2]};const cr=(a,b)=>{const[x,y]=[lum(a),lum(b)].sort((p,q)=>q-p);return (x+.05)/(y+.05)};
let bad=0;const chk=(n,a,b,min=4.5)=>{const v=cr(a,b);if(v<min){bad++;console.log('LOW',n,v.toFixed(2))}};
for(const[t,c]of Object.entries(V.themes)){for(const k of['text','sub','link','ok','warn','bad'])for(const b of['bg','hover'])chk(`${t} ${k}/${b}`,c[k],c[b]);for(const k of['text','sub','warn'])chk(`${t} ${k}/warnBg`,c[k],c.warnBg);chk(t+' text/ctl',c.text,c.ctl);chk(t+' text/seg',c.text,c.seg);chk(t+' sub/field',c.sub,c.field);chk(t+' white/pri','#FFFFFF',c.pri)}
for(const[t,p]of Object.entries(T.pals))for(const k in p)if(k!='bg')chk(`${t} ${k}`,p[k],p.bg,k=='line'?3:4.5);
console.log(order.length,'boards, low contrast:',bad);
