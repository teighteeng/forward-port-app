// Made-up hosts only. Addresses are from the documentation ranges (RFC 5737, RFC 3849).
export const P=(port,proc,bind,o={})=>({port,proc,bind,...o});
// A tunnel has two separate facts. st: what the tunnel does. acc (reverse only): who can connect while it is open.
// st: listening | stopped (open, but nothing answers) | probing (nothing open yet) | held, closed, changed (closed until the user chooses) | inuse | low | disabled | reconnecting | lost | off
// acc: server | kept (asked for anyone, got server only) | anyone | unknown (the user opened it although the scan cannot tell)
export const T=(dir,mac,srv,proc,o={})=>({dir,mac:String(mac),srv:String(srv),proc,st:'listening',...(dir=='R'?{acc:'server'}:{}),...o});
export const isOpen=t=>t.st=='listening'||t.st=='stopped';
export const isAnyone=t=>t.dir=='R'&&isOpen(t)&&['anyone','unknown'].includes(t.acc);
export const isAsking=t=>['held','closed','changed'].includes(t.st);
export const needsLook=t=>isAnyone(t)||isAsking(t)||['stopped','inuse','low','disabled','lost'].includes(t.st);
// One wording for both shells. `m` is what the shell calls the local computer.
export function notice(t,host,m,user='deploy'){const s=t.srv,by={
 probing:`Checking who could connect to port ${s} on ${host}. Nothing is open yet.`,
 held:t.unsure?`The scan cannot tell who could connect to port ${s} on ${host}. The tunnel stays closed until you choose.`:`${host} would now open port ${s} to anyone. The tunnel stays closed until you choose.`,
 closed:`You asked for server only, but ${host} opened port ${s} to anyone for a moment. Forward Port closed it at once.`,
 changed:`${t.proc} now uses port ${t.mac} on ${m}, in place of ${t.was}. Port ${s} was open to anyone, so Forward Port closed it until you choose.`,
 inuse:`Port ${s} on ${host} is already used by ${t.by??'another program'}.`,
 low:`Ports below 1024 on ${host} need a root login. You are logged in as ${user}.`,
 disabled:`${host} refused port ${s} and gave no reason. Reverse tunnels are probably turned off there.`,
 stopped:t.dir=='L'?`Nothing answers on port ${s} of the server. ${t.proc} may have stopped. The tunnel is still open.`:isAnyone(t)?`${t.proc} has stopped on ${m}, but port ${s} on ${host} is still open to anyone.`:`${t.proc} has stopped on ${m}. The tunnel is still open, but nothing answers on port ${t.mac}.`}[t.st];
 if(by||!isOpen(t)||t.dir=='L')return by;
 return t.acc=='unknown'?`You opened port ${s} although the scan cannot tell who can connect. Treat it as open to anyone.`:t.acc=='kept'?`You asked for anyone, but ${host} keeps port ${s} to programs on the server itself. Its GatewayPorts setting decides this. The tunnel works.`:t.was?`${t.proc} now answers on port ${t.mac} of ${m}. It was ${t.was} when you exposed it.`:undefined}
export const hint={3306:'mysql',5432:'postgres',6379:'redis',9200:'elasticsearch',27017:'mongodb'};
export const demo={
 connected:[{name:'atlas-staging',user:'deploy@192.0.2.17',n:3,ports:'5432, 6379, 3000'},{name:'pine-metrics',user:'ops@192.0.2.40',n:1,ports:'9090'}],
 others:[{name:'birch-web-1',user:'deploy@198.51.100.11'},{name:'birch-web-2',user:'deploy@198.51.100.12'},{name:'cedar-build',user:'ci@build.example.net'},{name:'edge-gate',user:'jump@203.0.113.5'},
  {name:'maple-db',user:'admin@maple-db',via:'edge-gate'},{name:'maple-cache',user:'admin@maple-cache',via:'edge-gate'},{name:'old-wiki',user:'root@198.51.100.80',down:true}],
 host:{name:'atlas-staging',user:'deploy@192.0.2.17',ms:24,scanned:'8 s ago',
  tunnels:[T('L','localhost:5432',5432,'postgres',{saved:true,login:true,auto:true}),T('L','localhost:6379',6379,'redis-server'),T('R',3000,3000,'node')],
  server:[P(22,'sshd','0.0.0.0'),P(80,'nginx','0.0.0.0'),P(443,'nginx','0.0.0.0'),P(3100,'grafana','127.0.0.1'),P(4317,'otelcol','127.0.0.1'),P(5432,'postgres','127.0.0.1',{at:'localhost:5432'}),P(5672,'beam.smp','0.0.0.0'),
   P(6379,'redis-server','127.0.0.1',{at:'localhost:6379'}),P(8080,'java','0.0.0.0'),P(8443,'caddy','0.0.0.0'),P(9090,'prometheus','127.0.0.1'),P(9100,'node_exporter','0.0.0.0'),P(9200,'java','127.0.0.1'),P(15672,'beam.smp','0.0.0.0')],
  mac:[P(3000,'node','127.0.0.1',{access:'server',srv:3000}),P(4000,'python3','127.0.0.1'),P(8025,'mailpit','127.0.0.1'),P(8080,'java','0.0.0.0'),P(7000,'ControlCenter','0.0.0.0',{sys:true}),P(49152,'rapportd','0.0.0.0',{sys:true})]}
};
const H=demo.host;
export const allTunnels=[...H.tunnels.map(t=>({...t,host:H.name})),T('L','localhost:9090',9090,'prometheus',{host:'pine-metrics',saved:true,auto:true}),
 T('L','localhost:8443',443,'nginx',{host:'birch-web-1',st:'off',saved:true,login:true,auto:true}),T('R',8025,8025,'mailpit',{host:'cedar-build',st:'off',saved:true})];
// The same list on a bad day: problems and open ports first.
export const badTunnels=[T('R',3000,3000,'node',{host:'atlas-staging',st:'held',saved:true,auto:true}),T('L','localhost:6379',6379,'redis-server',{host:'atlas-staging',st:'stopped'}),T('R',4000,4000,'python3',{host:'atlas-staging',st:'stopped',acc:'anyone'}),
 T('L','localhost:5432',5432,'postgres',{host:'atlas-staging',saved:true,login:true,auto:true}),T('L','localhost:15432',5432,'postgres',{host:'pine-metrics'}),T('L','localhost:9090',9090,'prometheus',{host:'pine-metrics',st:'reconnecting',saved:true,auto:true}),allTunnels[4]];
const long='northwind-production-eu-central-1-postgres-replica-02';
const others=[{name:'northwind-production-eu-central-1-postgres-replica-03',user:'svc-forwarding-readonly@replica-03.db.eu-central-1.northwind.example.com'},
 {name:'northwind-production-eu-central-1-postgres-replica-04',user:'svc-forwarding-readonly@replica-04.db.eu-central-1.northwind.example.com',via:'northwind-production-eu-central-1-bastion'},{name:'x',user:'a@203.0.113.9'},{name:'nas',user:'home@nas.example.net',down:true}];
let i=0;for(const s of['fir','oak','elm','ash','yew','larch','rowan','alder'])for(const k of['web','api','db','cache','queue','cron','logs']){if(others.length>=57)break;i++;others.push({name:`${s}-${k}`,user:`deploy@198.51.100.${i+20}`,...(i%9==0?{down:true}:i%4==0?{via:'edge-gate'}:{})})}
const procs=['java','node','beam.smp','nginx','python3.12','envoy','kubelet','containerd','gunicorn: worker [payments-reconciliation]','postgres'];
const tn=[T('R',49152,49152,'Google Chrome Helper (Renderer)',{acc:'anyone'}),T('L','localhost:15432',5432,'postgres'),T('L','localhost:8844',8844,'com.northwind.payments.reconciliation.Main')];
for(let k=5;k<14;k++)tn.push(T('L',`localhost:${8000+k*211}`,8000+k*211,procs[k%10],k%2?{saved:true}:{}));
const server=[];for(let k=0;k<200;k++){const port=k<4?[22,80,443,5432][k]:8000+k*211,t=tn.find(t=>t.dir=='L'&&t.srv==port);
 server.push(P(port,k<3?['sshd','nginx','nginx'][k]:k==3?'postgres':k==4?'com.northwind.payments.reconciliation.Main':procs[k%10],k%7==5?'[2001:db8:85a3::8a2e:370:7334]':k%2?'127.0.0.1':'0.0.0.0',t?{at:t.mac}:{}))}
const u2='svc-forwarding-readonly@replica-02.db.eu-central-1.northwind.example.com';
export const worst={
 connected:[{name:long,user:u2,n:12,mark:'1 open to anyone'},{name:'atlas-staging',user:'deploy@192.0.2.17',n:1,ports:'5432'},{name:'pine-metrics',user:'ops@192.0.2.40',n:0}],others,
 host:{name:long,user:u2,ms:1204,scanned:'8 s ago',tunnels:tn,server,
  mac:[P(631,'cupsd','127.0.0.1'),P(8080,'com.northwind.payments.reconciliation.Main','[2001:db8:85a3::8a2e:370:7334]'),P(49152,'Google Chrome Helper (Renderer)','127.0.0.1',{access:'anyone',srv:49152})]},
 bare:{name:'pine-metrics',user:'ops@192.0.2.40',ms:31,scanned:'just now',tunnels:[],server:[P(9090,'prometheus','127.0.0.1')],
  mac:[P(3000,'Google Chrome Helper (Renderer)','127.0.0.1'),P(8080,'com.northwind.payments.reconciliation.Main','[2001:db8:85a3::8a2e:370:7334]')]}
};
worst.all=[{...tn[0],host:long},T('L','localhost:5432',5432,'postgres',{host:'atlas-staging'}),...tn.slice(1).map(t=>({...t,host:long})),T('R',8080,8080,'com.northwind.payments.reconciliation.Main',{host:others[0].name,st:'off',saved:true,login:true,auto:true})];
export function check(h){const seen=new Set();for(const t of h.tunnels){if(t.dir=='L'){if(seen.has(t.mac))throw Error('local port twice '+t.mac);seen.add(t.mac);if(h.server.length&&!h.server.some(p=>String(p.port)==t.srv&&p.at==t.mac))throw Error(`${h.name}: ${t.mac} missing from server ports`)}
 else if(h.mac.length&&!h.mac.some(p=>String(p.port)==t.mac&&(p.gone||p.access)))throw Error(`${h.name}: ${t.mac} missing from local ports`)}}
check(demo.host);check(worst.host);if(others.length!==57)throw Error('host count');
