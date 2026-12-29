'use strict';
const $ = selector => document.querySelector(selector);
const $$ = selector => [...document.querySelectorAll(selector)];
const BASE = location.pathname.indexOf('/app/bmusic')===0 ? '/app/bmusic' : '';
const mediaUrl = u => u && u.startsWith('/api/') ? BASE + u : u;
const shapes = {
  compass:'<circle cx="12" cy="12" r="9"/><path d="m16.1 7.9-2.5 5.7-5.7 2.5 2.5-5.7z"/>',
  heart:'<path d="M20 5.7a5.4 5.4 0 0 0-7.6 0l-.4.4-.4-.4a5.4 5.4 0 0 0-7.6 7.7l8 7.3 8-7.3a5.4 5.4 0 0 0 0-7.7Z"/>',
  tray:'<path d="M12 3v12m-5-5 5 5 5-5M3 14v4a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-4"/>',
  folder:'<path d="M21.5 8a2 2 0 0 0-2-2H11L9 4H4.5a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h15a2 2 0 0 0 2-2zM3 10h18"/>',
  settings:'<path d="m9.5 4.3.6-2h3.8l.6 2 2.3 1.3 2.1-.4 1.9 3.3-1.5 1.7v3.5l1.5 1.8-1.9 3.3-2.1-.5-2.3 1.4-.6 2h-3.8l-.6-2-2.3-1.4-2.1.5-1.9-3.3 1.5-1.8v-3.5L3.2 8.5l1.9-3.3 2.1.4z"/><circle cx="12" cy="12" r="3.4"/>',
  user:'<circle cx="12" cy="8" r="4"/><path d="M4.5 20a7.8 7.8 0 0 1 15 0"/>',
  down:'<path d="m6 9 6 6 6-6"/>',up:'<path d="m6 15 6-6 6 6"/>',right:'<path d="m9 6 6 6-6 6"/>',
  search:'<circle cx="10.5" cy="10.5" r="7.5"/><path d="m16.3 16.3 5 5"/>',
  clipboard:'<rect x="8" y="2" width="8" height="5" rx="2"/><path d="M8 4H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2h-2M9 12h6m-6 4h5"/>',
  sliders:'<path d="M3 7h4m5 0h9M3 17h9m5 0h4"/><circle cx="9.5" cy="7" r="2.5"/><circle cx="14.5" cy="17" r="2.5"/>',
  close:'<path d="M6 6l12 12M6 18 18 6"/>',check:'<path d="m4 12 5 5L20 6"/>',
  shuffle:'<path d="M3 6h2c5 0 8 12 13 12h3m-3-3 3 3-3 3M3 18h2c2 0 3.7-2 4.6-3.2m4.8-5.6C15.7 7.3 17 6 19 6h2m-3 3 3-3-3-3"/>',
  arrow:'<path d="M5 19 19 5M6 5h13v13"/>',back:'<path d="M20 12H4m7-7-7 7 7 7"/>',
  grid:'<rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>',
  list:'<path d="M4 6h1m-1 6h1m-1 6h1M10 6h10m-10 6h10m-10 6h10"/>',
  scan:'<path d="M3 8V5a2 2 0 0 1 2-2h3m8 0h3a2 2 0 0 1 2 2v3m0 8v3a2 2 0 0 1-2 2h-3M8 21H5a2 2 0 0 1-2-2v-3m5-6v4m4-7v10m4-7v4"/>',
  trash:'<path d="M3 6h18M5 6l1 15h12l1-15M9 6V3h6v3m-5 5v5m4-5v5"/>',
  stack:'<path d="m3 7 9-4 9 4-9 4zM3 12l9 4 9-4M3 17l9 4 9-4"/>',
  play:'<path fill="currentColor" d="M6 4a.7.7 0 0 1 1-.6l13 8a.7.7 0 0 1 0 1.2l-13 8a.7.7 0 0 1-1-.6z"/>',
  pause:'<path stroke-width="4" d="M8 5v14M16 5v14"/>',
  note:'<path d="M8 17V5l12-2v12M8 9l12-2"/><ellipse cx="5" cy="17.5" rx="3" ry="2.5"/><ellipse cx="17" cy="15.5" rx="3" ry="2.5"/>',
  volume:'<path d="M3 9h4l5-5v16l-5-5H3zM16 8a6 6 0 0 1 0 8m3-11a10 10 0 0 1 0 14"/>',
  mute:'<path d="M3 9h4l5-5v16l-5-5H3zM16 10l5 5m0-5-5 5"/>',
  edit:'<path d="M14 6 18 2l4 4-4 4m-4-4L3 17l-1 5 5-1 11-11zM14 21h7"/>',
  copy:'<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M15 5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2"/>',
  alert:'<circle cx="12" cy="12" r="9"/><path d="M12 7v6m0 3v.1"/>',
  disc:'<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/><path d="M6.5 11A6 6 0 0 1 11 6.5M17.5 13A6 6 0 0 1 13 17.5"/>'
};
shapes.download = shapes.tray;
function icon(key,filled=false){
  return `<svg viewBox="0 0 24 24" aria-hidden="true" stroke="currentColor" stroke-width="1.8" fill="${filled?'currentColor':'none'}" stroke-linecap="round" stroke-linejoin="round">${shapes[key]}</svg>`;
}
$$('[data-icon]').forEach(i=>i.outerHTML=icon(i.dataset.icon));
function esc(value){
  return String(value ?? '').replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}
function action(id,label,key,extra='',filled=false){
  return `<button class="ico ${extra}" data-action="${id}" title="${esc(label)}" aria-label="${esc(label)}">${icon(key,filled)}</button>`;
}
const spin='<i class="spin" aria-hidden="true"></i>';
const img = (url,small=true)=> url ? BASE+'/api/img?'+(small?'w=480&':'')+'url='+encodeURIComponent(url) : '';
const art = url=>icon('note')+(url?`<img loading="lazy" src="${esc(url)}" alt="">`:'');
document.addEventListener('error',ev=>{if(ev.target instanceof HTMLImageElement)ev.target.hidden=true},true);
function read(key,fallback){
  try{return JSON.parse(localStorage.getItem('bmusic.'+key))??fallback}catch{return fallback}
}
function write(key,value){
  try{localStorage.setItem('bmusic.'+key,JSON.stringify(value));return true}catch{toast('浏览器不允许保存本地数据');return false}
}
async function api(path,body,signal){
  const r=await fetch(BASE+'/api/'+path,{signal,...(body===undefined?{}:{
    method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)
  })});
  const data=await r.json().catch(()=>({error:'服务返回了无效数据'}));
  if(!r.ok||data.ok===false||data.error&&path!=='config')throw new Error(data.error||'操作失败');
  return data;
}
let toastTimer;
function toast(message){
  const el=$('#meta');
  el.textContent=message;
  el.hidden=false;
  clearTimeout(toastTimer);
  toastTimer=setTimeout(()=>{el.hidden=true},3500);
}
function fmtSec(seconds){
  const n=Math.max(0,Math.floor(Number(seconds)||0));
  return Math.floor(n/60)+':'+String(n%60).padStart(2,'0');
}
function fmtSize(n){return n>=1048576?(n/1048576).toFixed(1)+' MB':Math.ceil(n/1024)+' KB'}
function humanPlay(n){return (n>=10000?(n/10000).toFixed(1)+' 万':n)+' 播放'}
const genres=[
  ['华语流行','Mandopop','华语流行歌曲'],['摇滚','Rock','摇滚乐队 现场'],['电子','Electronic','电子音乐'],
  ['爵士','Jazz','爵士乐'],['轻音乐','Easy listening','舒缓轻音乐'],['古典','Classical','古典音乐']
];
$('#genres').innerHTML=genres.map(([name,en],i)=>`
  <button class="genre" data-id="${i}">
    <i class="art" style="background-position:${i%3*50}% ${i>=3?100:0}%"></i>
    <span>${name}<small>${en}</small></span>${icon('arrow')}
  </button>`).join('');
$('#genres').onclick=e=>{
  const btn=e.target.closest('.genre');
  if(btn)searchFor(genres[btn.dataset.id][2]);
};
$('#shuffle').onclick=()=>{
  const words=['独立民谣','复古 City Pop','Lo-fi 轻音乐','钢琴独奏','华语经典现场','爵士黑胶','电影配乐','巴萨诺瓦','蒸汽波','国风纯音乐','后摇','管弦乐团'];
  searchFor(words[Math.floor(Math.random()*words.length)]);
};

// 下载参数使用后端默认值，本浏览器的显式选择优先。
const formats=['auto','mp3','flac','m4a','wav'];
const formatLabel=f=>f==='auto'?'最高音质':f?.toUpperCase();
const videoOptions=$$('[data-video]');
for(const box of videoOptions)box.onchange=()=>videoOptions.forEach(el=>el.checked=box.checked);
function loadPrefs(server={}){
  const saved=read('preferences',{});
  const p={artist:'',subdir:'artist',auto_guess:true,save_cover:false,tag_mode:'auto',...server,...saved};
  // 首次升级时重置旧版固定格式，之后仍记住用户主动指定的格式。
  if(!formats.includes(saved.format)||!saved.formatUser||!saved.qualityVersion)p.format='auto';
  return p;
}
let prefs=loadPrefs();
let user={},folder='',outDirServer='',dirCurrent='',settingsFormat;
function formatButtons(node,value){
  node.innerHTML=formats.map(f=>`<button type="button" data-fmt="${f}" aria-pressed="${f===value}">${formatLabel(f)}</button>`).join('');
}
function showFormat(){
  formatButtons($('.formatbar [data-formats]'),prefs.format);
  $('#selectedFormat').textContent=formatLabel(prefs.format);
}
function showFolder(path){
  if(!path)return;
  folder=path;
  $('#outdir').textContent=path;
  $('#settingsFolder span').textContent=path;
  $('#btnOpenDir').title='设置下载目录 · '+path;
}
function showSettings(){
  settingsFormat=prefs.format;
  formatButtons($('#settings [data-formats]'),settingsFormat);
  $('#artistInput').value=prefs.artist;
  $('#tagMode').value=prefs.tag_mode;
  $('#autoGuess').checked=prefs.auto_guess;
  $('#saveCover').checked=prefs.save_cover;
  $('#subdir').checked=prefs.subdir==='artist';
  $('#settings').showModal();
}
$$('[data-formats]').forEach(el=>el.onclick=ev=>{
  const fmt=ev.target.closest('[data-fmt]')?.dataset.fmt;
  if(!fmt)return;
  if(el.closest('#settings')){
    settingsFormat=fmt;
    formatButtons(el,fmt);
  }else{
    prefs.format=fmt;
    write('preferences',{...read('preferences',{}),format:fmt,formatUser:true,qualityVersion:1});
    showFormat();
  }
});
$$('[data-settings]').forEach(b=>{b.setAttribute('aria-label','下载设置');b.onclick=showSettings});
$('#settingsForm').onsubmit=e=>{
  e.preventDefault();
  prefs={format:settingsFormat,formatUser:true,qualityVersion:1,artist:$('#artistInput').value.trim(),tag_mode:$('#tagMode').value,
    subdir:$('#subdir').checked?'artist':'none',save_cover:$('#saveCover').checked,auto_guess:$('#autoGuess').checked};
  showFormat();
  $('#settings').close();
  if(write('preferences',prefs))toast('下载设置已保存到此浏览器');
};
function paintLogin(data){
  user=data;
  $('#uname').textContent=data.logged_in?(data.uname||'已登录'):'登录';
  $('.avatar').classList.toggle('signed',!!data.logged_in);
  if(data.logged_in)$('.avatar').textContent=Array.from(data.uname||'B')[0].toUpperCase();
  else $('.avatar').innerHTML=icon('user');
  $('#btnLogin').setAttribute('aria-label',data.logged_in?'管理 B 站账号':'登录 B 站');
}
$('#btnLogin').onclick=()=>{
  const on=user.logged_in;
  $('#loginStatus').textContent=on?'当前账号 · '+user.uname+(user.vip?' · 大会员':''):'使用哔哩哔哩 App 扫码登录';
  $('#loginError').textContent='';
  $('#logout').hidden=!on;
  $('#loginSubmit').textContent=on?'切换账号':'登录';
  $('#manualLogin').open=false;
  $('#loginSubmit').hidden=true;
  $('#qrBox').hidden=false;
  $('#login').showModal();
  startQr();
};
let qrRequest,qrTimer;
function stopQr(){
  clearTimeout(qrTimer);
  qrRequest?.abort();
  qrRequest=null;
  $('#qrCanvas').hidden=true;
}
function paintQr(rows){
  const canvas=$('#qrCanvas'),ctx=canvas.getContext('2d');
  const cell=6;
  canvas.width=canvas.height=(rows.length+8)*cell;
  ctx.fillStyle='white';ctx.fillRect(0,0,canvas.width,canvas.height);
  ctx.fillStyle='#100f17';
  rows.forEach((line,y)=>[...line].forEach((bit,x)=>{
    if(bit==='1')ctx.fillRect((x+4)*cell,(y+4)*cell,cell,cell);
  }));
  canvas.hidden=false;
}
async function startQr(){
  stopQr();
  const hint=$('#qrHint'),req=qrRequest=new AbortController();
  $('#loginError').textContent='';
  hint.textContent='正在获取二维码…';
  const send=body=>api('login/qr',body,req.signal);
  const fail=e=>{if(!req.signal.aborted){stopQr();hint.textContent=e.message}};
  try{
    const {rows,session}=await send({action:'generate'});
    if(req.signal.aborted)return;
    paintQr(rows);
    hint.textContent=user.logged_in?'扫码切换账号':'等待扫码';
    async function pollQr(){
      try{
        const result=await send({action:'poll',session});
        if(req.signal.aborted)return;
        if(result.logged_in){
          paintLogin(result);$('#login').close();toast('已登录 · '+result.uname);return;
        }
        if(result.status==='expired'){stopQr();hint.textContent='二维码已过期，请刷新';return}
        if(result.status==='scanned')hint.textContent='已扫码，请在手机上确认登录';
        qrTimer=setTimeout(pollQr,2000);
      }catch(e){fail(e)}
    }
    qrTimer=setTimeout(pollQr,2000);
  }catch(e){fail(e)}
}
$('#refreshQr').onclick=startQr;
$('#manualLogin').ontoggle=()=>{
  if(!$('#login').open)return;
  const manual=$('#manualLogin').open;
  $('#cookie').required=manual;
  $('#loginSubmit').hidden=!manual;
  $('#qrBox').hidden=manual;
  if(manual)stopQr();else if(!qrRequest)startQr();
};
$('#login').onclose=()=>{stopQr();$('#cookie').value=''};
async function changeLogin(sessdata){
  stopQr();
  const buttons=$$('#login button:not([data-close])');
  buttons.forEach(b=>b.disabled=true);
  try{
    const data=await api('login',{sessdata});
    paintLogin(data);
    $('#login').close();
    toast(data.logged_in?'账号已登录':'已退出登录');
  }catch(e){$('#loginError').textContent=e.message}
  finally{buttons.forEach(b=>b.disabled=false)}
}
$('#loginForm').onsubmit=e=>{e.preventDefault();const v=$('#cookie').value.trim();if(v)changeLogin(v)};
$('#logout').onclick=()=>changeLogin('');
$$('[data-close]').forEach(btn=>btn.onclick=()=>btn.closest('dialog').close());
function confirmAction(title,description,label,callback,copy=''){
  $('#confirmTitle').textContent=title;
  $('#confirmText').textContent=description;
  $('#copyBox').hidden=!copy;
  $('#copyBox').value=copy;
  $('#accept').textContent=label;
  $('#accept').onclick=()=>{$('#confirmBox').close();callback()};
  $('#confirmBox').showModal();
  if(copy)$('#copyBox').select();
}
async function copyText(value){
  try{await navigator.clipboard.writeText(value);toast('路径已复制')}
  catch{
    confirmAction('复制路径','选中后按 ⌘C 或 Ctrl+C 复制。','完成',()=>{},value);
  }
}
async function openFolder(){
  try{
    const r=await fetch(BASE+'/api/open-dir',{method:'POST'}).then(r=>r.json());
    if(!r.ok)confirmAction('下载目录',r.hint||'请在服务器上查看此目录。','复制路径',()=>copyText(folder),folder);
  }catch{toast('无法打开下载目录')}
}
$('#btnOpenDir').onclick=$('#folder').onclick=$('#settingsFolder').onclick=openFolder;

function dirMessage(message){
  const el=$('#dirError');
  el.textContent=message||'';
  el.hidden=!message;
}
function renderDirRoots(roots){
  const box=$('#dirRoots');
  box.innerHTML=(roots||[]).map(r=>`<button type="button" data-root="${esc(r.path)}">${esc(r.name)}</button>`).join('');
  box.hidden=!box.innerHTML;
}
async function browseDir(path){
  dirMessage('');
  let r;
  try{
    const res=await fetch(BASE+'/api/fs'+(path?'?path='+encodeURIComponent(path):''));
    r=await res.json().catch(()=>({error:'服务返回了无效数据'}));
    if(!res.ok||r.error)throw new Error(r.error||'无法读取目录');
  }catch(e){dirMessage(e.message||'无法读取目录');return}
  renderDirRoots(r.roots);
  if(!r.path){
    dirCurrent='';
    $('#dirNow').textContent='选择存储位置';
    $('#dirPath').value='';
    $('#dirUp').disabled=true;
    $('#dirList').innerHTML='<p class="muted">请选择一个存储位置，或输入绝对路径后点“前往”。</p>';
    return;
  }
  dirCurrent=r.path;
  $('#dirNow').textContent=r.path;
  $('#dirPath').value=r.path;
  $('#dirUp').disabled=!r.parent;
  $('#dirUp').dataset.parent=r.parent||'';
  const dirs=r.dirs||[];
  $('#dirList').innerHTML=dirs.length?dirs.map(d=>`<button type="button" data-dir="${esc(d.path)}">${icon('folder')}<span>${esc(d.name)}</span></button>`).join(''):'<p class="muted">这里没有子文件夹，可以直接使用此目录。</p>';
}
async function openDirPicker(){
  dirMessage('');
  const dialog=$('#dirDialog');
  if(!dialog.open)dialog.showModal();
  $('#dirNewName').value='';
  const start=outDirServer||dirCurrent;
  await browseDir(start);
}
$('#dirRoots').onclick=e=>{const b=e.target.closest('[data-root]');if(b)browseDir(b.dataset.root)};
$('#dirList').onclick=e=>{const b=e.target.closest('[data-dir]');if(b)browseDir(b.dataset.dir)};
$('#dirUp').onclick=e=>{const parent=e.currentTarget.dataset.parent;if(parent)browseDir(parent)};
$('#dirGo').onclick=()=>{const p=$('#dirPath').value.trim();if(!p){dirMessage('请输入目录路径');return}browseDir(p)};
$('#dirPath').onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();$('#dirGo').click()}};
async function saveOutDir(path,create=false){
  dirMessage('');
  try{
    const r=await api('outdir',{path,create});
    outDirServer=r.out_dir;
    showFolder(r.out_dir_host||r.out_dir);
    $('#dirDialog').close();
    toast('下载目录已更新');
    return r;
  }catch(e){dirMessage(e.message||'保存下载目录失败');return null}
}
$('#dirUse').onclick=async()=>{
  if(!dirCurrent){dirMessage('请先选择一个目录');return}
  await saveOutDir(dirCurrent);
};
$('#dirNew').onclick=async()=>{
  const name=$('#dirNewName').value.trim();
  if(!dirCurrent){dirMessage('请先进入一个目录');return}
  if(!name||name==='.'||name==='..'||name.includes('/')||name.includes('\\')){dirMessage('请输入文件夹名称（不能包含 /）');return}
  await saveOutDir(dirCurrent.replace(/\/+$/,'')+'/'+name,true);
};
$('#btnOpenDir').onclick=$('#folder').onclick=$('#settingsFolder').onclick=openDirPicker;

// 首屏加载不等待外部登录验证。
showFormat();
api('config').then(c=>{
  paintLogin(c);
  outDirServer=c.out_dir||'';
  showFolder(c.out_dir_host||c.out_dir);
  prefs=loadPrefs({...c.naming,...(formats.includes(c.format)?{format:c.format}:{})});
  showFormat();
}).catch(()=>toast('未能加载服务设置'));


// 地址栏保留当前页面，返回首页、查看收藏时保留已选内容。
const picked=new Map(), pagesCache=new Map();
const likes=new Map(read('likes',[]).map(item=>[item.bvid,item]));
const audio=$('#paudio');
let route='home',items=[],query='',page=1,total=0,order='',controller;
let view=read('view','grid')==='list'?'list':'grid';
const q=$('#q');
const isLink=text=>/BV[0-9a-zA-Z]{10}|b23\.tv|bilibili\.com|bili2233\.cn/i.test(text);
function updateInput(){
  $('#clearQuery').hidden=!q.value;
  q.placeholder=window.innerWidth<370?'搜歌或粘贴链接':window.innerWidth<810?'搜索歌曲、歌手或粘贴链接':'搜索歌曲、歌手，或粘贴 B 站链接 / BV 号';
}
function showHistory(){
  const list=read('searches',[]);
  const el=$('#history');
  el.hidden=!!q.value.trim()||!list.length||document.activeElement!==q;
  if(el.hidden)return;
  el.innerHTML='<div>最近搜索<button type="button" id="forget">清空</button></div>'+
    list.map((v,i)=>`<button type="button" data-i="${i}">${esc(v)}</button>`).join('');
  $('#forget').onclick=()=>{write('searches',[]);el.hidden=true};
  el.querySelectorAll('[data-i]').forEach(btn=>btn.onclick=()=>searchFor(list[btn.dataset.i]));
}
q.oninput=()=>{updateInput();showHistory()};
q.onfocus=showHistory;
document.addEventListener('pointerdown',e=>{if(!e.target.closest('#search'))$('#history').hidden=true});
document.addEventListener('keydown',e=>{
  if(e.key==='Escape')$('#history').hidden=true;
  if(e.key==='/'&&!$('dialog[open]')&&!e.target.matches('input,select,textarea')&&!$('#hero').hidden){
    e.preventDefault();q.focus();
  }
});
$('#clearQuery').onclick=()=>{q.value='';updateInput();q.focus();showHistory()};
$('#search').onsubmit=e=>{
  e.preventDefault();
  if(q.value.trim())searchFor(q.value.trim());else q.focus();
};
q.onpaste=e=>{
  const text=e.clipboardData?.getData('text')?.trim();
  if(text&&isLink(text)){e.preventDefault();searchFor(text)}
};
$('#btnPaste').onclick=async()=>{
  try{
    const text=(await navigator.clipboard.readText()).trim();
    if(!text)return toast('剪贴板为空');
    if(isLink(text))searchFor(text);
    else{q.value=text;q.focus();q.oninput()}
  }catch{q.focus();toast('请在搜索框里手动粘贴链接')}
};
function searchFor(text){
  $('#history').hidden=true;
  q.blur();
  if(isLink(text)){
    // 粘贴的分享文本可能含追踪参数，不写入地址或搜索记录。
    history.pushState(null,'','#link');
    go('link');
    resolveTarget(text);
    return;
  }
  const url='#search?'+new URLSearchParams({q:text,order:$('#order').value});
  if(location.hash===url)readRoute();else location.hash=url;
}
function go(next){
  controller?.abort();
  controller=new AbortController();
  route=next;
  const home=route==='home', search=['link','search'].includes(route);
  const active=search?'home':route;
  $$('nav a').forEach(a=>{
    const current=a.id==='tab-'+active;
    a.classList.toggle('active',current);
    if(current)a.setAttribute('aria-current','page');else a.removeAttribute('aria-current');
  });
  document.title='bmusic · '+({home:'发现音乐',jobs:'下载管理',likes:'我的收藏'})[active];
  $('#hero').hidden=!home&&!search;
  $('#hero').classList.toggle('small',search);
  $('#explore').hidden=!home;
  $('#collection').hidden=home||route==='jobs';
  $('#jobs').hidden=route!=='jobs';
  $('#backSearch').hidden=!search;
  $('#order').hidden=route!=='search';
  $('#history').hidden=$('#loadMore').hidden=true;
  $('#resultTitle').textContent=route==='likes'?'我的收藏':route==='link'?'链接解析':'搜索结果';
  $('#resultCount').textContent='';
  $('#grid').replaceChildren();
  q.value='';
  updateInput();
  syncSelected();
  window.scrollTo(0,0);
}
function readRoute(){
  const [part,params]=location.hash.slice(1).split('?');
  const args=new URLSearchParams(params);
  const term=args.get('q')?.trim();
  if(part==='search'&&term){
    go('search');
    q.value=query=term;
    updateInput();
    $('#order').value=args.get('order')||'';
    order=$('#order').value;
    doSearch(1);
  }else if(part==='likes'){
    go('likes');render();
  }else if(part==='jobs'){
    go('jobs');renderTasks();
  }else{
    go('home');
    if(part==='link')history.replaceState(null,'','#home');
  }
}
window.addEventListener('hashchange',readRoute);
$('#backSearch').onclick=()=>location.hash='home';
$('#order').onchange=()=>searchFor(query);
window.addEventListener('resize',updateInput);
function blank(text,key='note',withAction=false){
  return `<div class="blank empty-action">${icon(key)}<span>${esc(text)}</span>${withAction?'<a class="ghost" href="#home">发现音乐</a>':''}</div>`;
}
async function doSearch(next){
  const signal=controller.signal;
  if(next===1){
    items=[];
    $('#grid').innerHTML=`<div class="blank">${spin}正在搜索…</div>`;
  }
  $('#loadMore').disabled=true;
  try{
    const data=await api('search?'+new URLSearchParams({q:query,order,page:next}),undefined,signal);
    if(signal.aborted)return;
    total=data.total||0;
    page=next;
    const seen=new Set(items.map(i=>i.bvid));
    const more=(data.items||[]).filter(i=>!seen.has(i.bvid));
    items.push(...more);
    if(next===1&&items.length)write('searches',[query,...read('searches',[]).filter(v=>v!==query)].slice(0,7));
    render();
    $('#loadMore').hidden=!more.length||page*20>=total;
  }catch(e){
    if(signal.aborted)return;
    if(next===1)$('#grid').innerHTML=blank(e.message,'alert');
    else toast(e.message);
  }finally{if(!signal.aborted)$('#loadMore').disabled=false}
}
$('#loadMore').onclick=()=>doSearch(page+1);
async function resolveTarget(text){
  const signal=controller.signal;
  q.value=text;
  updateInput();
  $('#grid').innerHTML=`<div class="blank">${spin}正在解析链接…</div>`;
  try{
    const data=await api('resolve?url='+encodeURIComponent(text),undefined,signal);
    if(signal.aborted)return;
    pagesCache.set(data.bvid,data);
    const it={bvid:data.bvid,title:data.title,pic:data.pic,author:data.author,part:data.page||1,duration:data.duration};
    items=[it];render();
    if(!data.page&&data.pages?.length>1)openPicker(it,data);
    else await submitItems([makePick(it,data,it.part)]);
  }catch(e){if(!signal.aborted)$('#grid').innerHTML=blank(e.message,'alert')}
}
function setView(next){
  view=next;
  $('#grid').className=view;
  $$('[data-view]').forEach(b=>b.setAttribute('aria-pressed',b.dataset.view===view));
}
$$('[data-view]').forEach(btn=>btn.onclick=()=>{write('view',btn.dataset.view);setView(btn.dataset.view)});
setView(view);
function selectedCount(id){return [...picked.values()].filter(i=>i.bvid===id).length}
function visibleItems(){return route==='likes'?[...likes.values()].reverse():items}
function render(){
  if(!['search','link','likes'].includes(route))return;
  const list=visibleItems();
  const saved=route==='likes';
  $('#resultCount').textContent=saved?list.length+' 首':route==='search'?'约 '+Number(total).toLocaleString()+' 个结果':'';
  $('#grid').innerHTML=list.map((it,i)=>{
    const checked=selectedCount(it.bvid),liked=likes.has(it.bvid);
    const parts=pagesCache.get(it.bvid)?.pages?.length||0;
    const label=checked?'取消选择':'选择歌曲或分 P';
    const subline=[it.author,it.play&&humanPlay(it.play),view==='list'&&it.duration].filter(Boolean).join(' · ');
    return `<article class="card ${checked?'sel':''}" data-index="${i}" data-bvid="${esc(it.bvid)}">
      <div class="thumb">
        ${art(img(it.pic))}
        ${it.duration?`<span class="dur">${esc(it.duration)}</span>`:''}
        ${parts>1?`<span class="parts">${parts} P</span>`:''}
        <button class="check" data-action="select" title="${label}" aria-label="${label}" aria-pressed="${!!checked}">${checked>1?checked:checked?icon('check'):''}</button>
        <button class="pv" data-action="preview" title="视频预览" aria-label="视频预览">${icon('play')}</button>
      </div>
      <div class="info-line">
        <button class="info" data-action="select" title="${esc(it.title)}" aria-pressed="${!!checked}"><strong>${esc(it.title)}</strong><small>${esc(subline||it.bvid)}</small></button>
        <div class="actions">
          ${action('like',liked?'取消收藏':'收藏','heart','favorite'+(liked?' on':''),liked)}
          ${action('download','直接下载（合集默认第 1 P）','download','qdl')}
        </div>
      </div>
    </article>`;
  }).join('')||blank(saved?'点击歌曲旁的爱心，收藏会保存在此浏览器。':'没找到相关内容，换个关键词试试。',saved?'heart':'search',saved);
  markPlayer();
}
function makePick(it,data,part){
  const page=data.pages?.find(p=>p.page===part);
  const title=data.pages?.length>1?`${it.title} - P${part} ${page?.part||''}`:it.title;
  return {bvid:it.bvid,part,title,author:it.author};
}
function deselectVideo(id){for(const [key,item] of picked)if(item.bvid===id)picked.delete(key)}
function syncSelected(){
  $('#selection').hidden=!picked.size||route==='jobs';
  $('#selectionText').textContent=`已选 ${picked.size} 首`;
  $('#btnDl').disabled=!picked.size||submitting;
}
$('#grid').onclick=async e=>{
  const button=e.target.closest('button[data-action]');
  if(!button)return;
  const card=button.closest('.card');
  const it=visibleItems()[Number(card.dataset.index)];
  const id=it.bvid, command=button.dataset.action;
  if(command==='preview')return playItem(it);
  if(command==='like'){
    if(likes.has(id))likes.delete(id);else likes.set(id,it);
    if(write('likes',[...likes.values()]))toast(likes.has(id)?'已收藏到此浏览器':'已取消收藏');
    render();return;
  }
  if(command==='select'&&selectedCount(id)){
    deselectVideo(id);render();syncSelected();return;
  }
  if(card.ariaBusy==='true')return;
  card.ariaBusy='true';
  card.querySelector('.check').innerHTML=spin;
  try{
    let data=pagesCache.get(id);
    if(!data){data=await api('pages?bvid='+encodeURIComponent(id));pagesCache.set(id,data)}
    if(!card.isConnected)return;
    if(command==='download')await submitItems([makePick(it,data,it.part||1)]);
    else if(data.pages?.length>1)openPicker(it,data);
    else picked.set(id+'#1',makePick(it,data,1));
  }catch(e){toast(e.message)}
  finally{if(card.isConnected)render();syncSelected()}
};
function picker(title,desc,choices,initial,done){
  const selected=new Set(initial);
  const list=$('#mList');
  $('#mTitle').textContent=title;
  $('#mDesc').textContent=desc;
  list.innerHTML=choices.map((v,i)=>`<label class="pit"><input type="checkbox" data-i="${i}"><span>${esc(v.label)}</span><small>${esc(v.time||'')}</small></label>`).join('');
  const update=()=>{
    list.querySelectorAll('input').forEach((input,i)=>input.checked=selected.has(i));
    $('#mHint').textContent=`已选 ${selected.size} / ${choices.length}`;
  };
  list.onchange=e=>{
    const i=Number(e.target.dataset.i);
    if(e.target.checked)selected.add(i);else selected.delete(i);
    update();
  };
  $('#mAll').onclick=()=>{choices.forEach((_,i)=>selected.add(i));update()};
  $('#mNone').onclick=()=>{selected.clear();update()};
  $('#mOk').onclick=()=>{
    done(choices.filter((_,i)=>selected.has(i)));
    $('#picker').close();
    render();syncSelected();
  };
  update();$('#picker').showModal();list.scrollTop=0;
}
function openPicker(it,data){
  const choices=data.pages.map(p=>({label:'P'+p.page+'　'+(p.part||it.title),page:p.page,time:typeof p.duration==='number'?fmtSec(p.duration):p.duration}));
  picker('选择分 P',it.title,choices,[],chosen=>{
    deselectVideo(it.bvid);
    chosen.forEach(c=>picked.set(it.bvid+'#'+c.page,makePick(it,data,c.page)));
  });
}
$('#countPicked').onclick=()=>{
  const choices=[...picked].map(([key,item])=>({key,item,label:item.title}));
  picker('已选歌曲','取消勾选可以从本次下载中移除歌曲。',choices,choices.map((_,i)=>i),chosen=>{
    picked.clear();chosen.forEach(c=>picked.set(c.key,c.item));
  });
};
$('#btnUnsel').onclick=()=>{picked.clear();syncSelected();render()};
let submitting=false;
async function submitItems(rows){
  if(!rows.length||submitting)return false;
  if(rows.length>500){toast('每批最多下载 500 个条目');return false}
  submitting=true;
  syncSelected();
  try{
    const save_video=videoOptions[0].checked;
    await api('download',{...prefs,items:rows,save_video});
    toast(`已加入队列 · ${rows.length} 首 · ${formatLabel(prefs.format)}${save_video?' + 视频 MP4':''}`);
    syncIfOffline();
    return true;
  }catch(e){toast(e.message);return false}
  finally{submitting=false;syncSelected()}
}
$('#btnDl').onclick=async()=>{
  const batch=new Map(picked);
  if(await submitItems([...batch.values()])){
    for(const [key,item] of batch)if(picked.get(key)===item)picked.delete(key);
    render();syncSelected();
  }
};


// 试听和已下载文件共用一个播放器。
let playback=null, playSerial=0;
const picture=$('#picture'),screenBox=$('#screen');
function resetPicture(){
  picture.pause();
  picture.removeAttribute('src');
  picture.load();
  picture.hidden=audio.hidden=screenBox.hidden=true;
  $('#pArt').disabled=true;
}
function syncPicture(force=false){
  if(picture.hidden||screenBox.hidden||!picture.readyState)return;
  if(picture.seeking&&!force)return;
  const drift=picture.currentTime-audio.currentTime;
  if(force||Math.abs(drift)>.3)picture.currentTime=audio.currentTime;
  picture.playbackRate=Math.abs(drift)<.04?1:Math.max(.9,Math.min(1.1,1-drift*.5));
}
function playPicture(){
  if(picture.hidden||screenBox.hidden||audio.paused)return;
  syncPicture();
  picture.play().catch(e=>{if(e.name!=='AbortError'&&!picture.hidden)pictureFailed()});
}
function pictureFailed(){
  if(picture.hidden)return;
  resetPicture();
  toast('视频画面暂不可用，继续播放音频');
}
function showPicture(show){
  screenBox.hidden=!show;
  if(!show){
    picture.pause();
    if(document.fullscreenElement===screenBox)document.exitFullscreen();
  }else playPicture();
}
$('#pArt').onclick=()=>showPicture(screenBox.hidden);
$('#hideVideo').onclick=()=>showPicture(false);
$('#expandVideo').onclick=async()=>{
  try{
    if(document.fullscreenElement)await document.exitFullscreen();
    else await screenBox.requestFullscreen();
  }catch{toast('当前浏览器不支持全屏')}
};
document.addEventListener('fullscreenchange',()=>$('#expandVideo').textContent=document.fullscreenElement?'退出全屏':'全屏');
picture.onclick=audio.onclick=togglePlay;
picture.onerror=pictureFailed;
picture.onloadedmetadata=()=>syncPicture(true);
audio.addEventListener('playing',playPicture);
for(const name of ['pause','waiting','seeking','ended'])audio.addEventListener(name,()=>picture.pause());
audio.addEventListener('seeked',()=>{syncPicture(true);playPicture()});
audio.addEventListener('timeupdate',()=>syncPicture());
function markPlayer(){
  $$('.card .pv').forEach(b=>{
    const on=b.closest('.card').dataset.bvid===playback?.bvid;
    b.classList.toggle('on',on);
    b.innerHTML=on&&playback.loading?spin:icon(on&&!audio.paused?'pause':'play');
    b.title=on&&!audio.paused?'暂停':'视频预览';
    b.setAttribute('aria-label',b.title);
  });
  $('#pToggle').innerHTML=icon(audio.paused?'play':'pause');
}
function displayTime(){
  const time=audio.currentTime||0;
  const duration=Number.isFinite(audio.duration)?audio.duration:playback?.duration||0;
  $('#pTime').textContent=fmtSec(time);
  $('#pDuration').textContent=fmtSec(duration);
  $('#pBar').value=duration?1000*time/duration:0;
}
function togglePlay(){
  if(!audio.paused)return audio.pause();
  audio.play().catch(e=>{if(e.name!=='AbortError')toast('无法播放音频，请检查来源或格式')});
}
async function playItem(item,local=false){
  const key=local?'file:'+item.id:item.bvid+'#'+(item.part||1);
  if(playback?.key===key&&!playback.loading)return togglePlay();
  const serial=++playSerial;
  audio.pause();
  resetPicture();
  audio.removeAttribute('src');audio.load();
  playback={key,bvid:local?null:item.bvid,loading:true};
  $('#player').hidden=true;
  markPlayer();
  try{
    const data=local?{...item,src:BASE+'/api/file?id='+encodeURIComponent(item.id)}:
      await api('preview?'+new URLSearchParams({bvid:item.bvid,part:item.part||1}));
    if(serial!==playSerial)return;
    playback.loading=false;
    playback.duration=data.duration;
    $('#pTitle').textContent=data.title;
    $('#pMeta').textContent=[data.artist||data.author,data.quality].filter(Boolean).join(' · ');
    $('#pArt').innerHTML=art(local?cover(data):img(data.pic));
    $('#player').hidden=false;
    if(data.video_src||local&&item.format==='mp4'){
      $('#pArt').disabled=false;
      screenBox.hidden=false;
      if(local)audio.hidden=false;
      else{
        picture.hidden=false;
        picture.muted=true;
        picture.src=mediaUrl(data.video_src);
      }
    }
    audio.src=mediaUrl(data.src);
    displayTime();
    togglePlay();
  }catch(e){
    if(serial===playSerial){playback=null;toast('试听失败 · '+e.message)}
  }finally{markPlayer()}
}
$('#pClose').onclick=()=>{
  resetPicture();
  playSerial++;playback=null;audio.pause();audio.removeAttribute('src');audio.load();
  $('#player').hidden=true;markPlayer();
};
$('#pToggle').onclick=togglePlay;
$('#pMute').onclick=()=>{
  audio.muted=!audio.muted;
  $('#pMute').innerHTML=icon(audio.muted?'mute':'volume');
  $('#pMute').title=audio.muted?'取消静音':'静音';
};
$('#pBar').oninput=e=>{
  const length=Number.isFinite(audio.duration)?audio.duration:playback?.duration||0;
  if(length)audio.currentTime=length*Number(e.target.value)/1000;
};
audio.ontimeupdate=audio.ondurationchange=displayTime;
audio.onpause=audio.onplay=audio.onended=markPlayer;
audio.onerror=()=>{if(audio.getAttribute('src')){picture.pause();toast('浏览器无法播放此文件，请检查来源或格式')}};
new ResizeObserver(()=>document.documentElement.style.setProperty('--dockheight',$('#dock').offsetHeight+'px')).observe($('#dock'));

// 快照和阶段变化更新列表，连续进度只修改对应行，保留按钮焦点和滚动位置。
let tasks=[],filter='all';
const samples=new Map();
function sampleDownload(t){
  if(t.stage!=='download'||(t.total&&t.got>=t.total)){samples.delete(t.id);return}
  const now=performance.now(),last=samples.get(t.id);
  if(!last||t.got<last.got||now-last.at>10000){
    samples.set(t.id,{at:now,got:t.got,rate:0});
  }else if(now-last.at>=150){
    const rate=(t.got-last.got)*1000/(now-last.at);
    samples.set(t.id,{at:now,got:t.got,rate:last.rate?last.rate*.65+rate*.35:rate});
  }
}
function transferDetails(t){
  const size=fmtSize(t.got)+(t.total?' / '+fmtSize(t.total):'');
  const rate=samples.get(t.id)?.rate;
  const eta=rate>0&&t.total>t.got?fmtSec(Math.ceil((t.total-t.got)/rate)):'';
  return [size,rate>0?fmtSize(rate)+'/s':'',eta?'预计剩余 '+eta:''];
}
function hasPercent(t){
  return t.stage==='download'?t.total>0:t.stage==='convert'&&t.percent>0;
}
function taskLabel(t){
  if(t.stage==='done')return t.note?.includes('已在库里')?'已存在':'已完成';
  if(!hasPercent(t))return t.status;
  return (t.stage==='download'?'下载 ':t.format==='mp4'?'合并 ':'处理 ')+Math.floor(t.percent)+'%';
}
function meter(t){
  if(!['download','convert'].includes(t.stage))return '';
  const value=hasPercent(t)?`aria-valuenow="${t.percent}"`:'';
  return `<div class="progress" role="progressbar" aria-label="${esc(t.status)}" ${value}><i style="width:${Number(t.percent)||0}%"></i></div>`+
    (t.stage==='download'?`<div class="transfer">${transferDetails(t).map(v=>`<span>${esc(v)}</span>`).join(' ')}</div>`:'');
}
function group(t){
  if(t.stage==='done')return 'done';
  if(t.stage==='error'||t.stage==='cancelled')return 'failed';
  return 'active';
}
function cover(t){return t.has_cover?BASE+'/api/cover?id='+encodeURIComponent(t.id)+'&v='+t.size:''}
function taskRow(t){
  const kind=group(t),ok=kind==='done',failed=kind==='failed';
  const video=t.format==='mp4';
  const desc=[t.artist||t.author,video?'视频 MP4':formatLabel(t.format),t.quality&&('源 '+t.quality),t.duration&&fmtSec(t.duration),t.size&&fmtSize(t.size)].filter(Boolean).join(' · ');
  const actions=ok?
    `<a class="ico" title="下载到本机" aria-label="下载到本机" download href="${BASE}/api/file?id=${encodeURIComponent(t.id)}">${icon('download')}</a>`+
      (video?'':action('edit','编辑歌曲信息','edit'))+action('copy','复制文件路径','copy')
    :failed?'<button class="quiet" data-action="retry">重试</button><button class="quiet" data-action="delete">删除</button>':t.stage==='cancelling'?'':'<button class="quiet" data-action="cancel">取消</button>';
  return `<div class="task ${kind}" data-id="${esc(t.id)}">
    <div class="album">${art(cover(t))}${ok?'<button title="播放文件" aria-label="播放文件" data-action="play">'+icon('play')+'</button>':''}</div>
    <div class="info">
      <strong title="${esc(t.file_name||t.title)}">${esc(t.title||t.bvid)}</strong>
      <small>${esc(desc)}</small>
      ${t.error?`<div class="error">${esc(t.error)}</div>`:''}
      ${meter(t)}
    </div>
    <div class="status" title="${esc(t.note)}">${ok?icon('check'):failed?icon('alert'):spin}<span>${esc(taskLabel(t))}</span></div>
    <div class="actions">${actions}</div>
  </div>`;
}
function renderTasks(){
  const active=tasks.filter(t=>group(t)==='active').length;
  $('#running').hidden=!active;
  $('#running').textContent=active;
  const recent=tasks.slice(0,3);
  $('#recent').innerHTML=recent.length?recent.map(taskRow).join(''):
    `<div class="blank">${icon('tray')}<span>还没有下载记录</span><button class="quiet" data-action="open">${icon('folder')}打开下载目录</button></div>`;
  $('#btnAuto').disabled=!tasks.some(t=>t.stage==='done'&&t.format!=='mp4')||renaming;
  $('#clearFailed').hidden=!tasks.some(t=>group(t)==='failed');
  $('#btnClear').disabled=!tasks.some(t=>group(t)!=='active');
  const tabs=[['all','全部'],['active','进行中'],['done','已完成'],['failed','失败与取消']];
  $('#filters').innerHTML=tabs.map(([value,label])=>{
    const n=value==='all'?tasks.length:tasks.filter(t=>group(t)===value).length;
    return `<button data-value="${value}" aria-pressed="${value===filter}">${label} ${n}</button>`;
  }).join('');
  const list=tasks.filter(t=>filter==='all'||filter===group(t));
  $('#tasksBody').innerHTML=list.map(taskRow).join('')||blank(tasks.length?'该状态下没有任务':'还没有下载记录','tray',!tasks.length);
}
$('#filters').onclick=e=>{
  const tab=e.target.closest('button');
  if(tab){filter=tab.dataset.value;renderTasks()}
};
function snapshot(data){
  if(data.storage_error)toast(data.storage_error);
  if(data.out_dir)outDirServer=data.out_dir;
  showFolder(data.out_dir_host||data.out_dir);
  tasks=data.items;
  samples.clear();
  tasks.forEach(sampleDownload);
  renderTasks();
}
function rowsFor(id){return $$(`.task[data-id="${CSS.escape(id)}"]`)}
function upsert(items){
  const byId=new Map(tasks.map(t=>[t.id,t]));
  let rebuild=false;
  for(const t of items){
    const old=byId.get(t.id);
    if(!old||group(old)!==group(t))rebuild=true;
    byId.set(t.id,t);
    sampleDownload(t);
  }
  tasks=[...byId.values()];
  if(rebuild){
    tasks.sort((a,b)=>b.created-a.created);
    renderTasks();
  }else{
    for(const t of items)for(const row of rowsFor(t.id))row.outerHTML=taskRow(t);
  }
}
function progress(delta){
  const t=tasks.find(t=>t.id===delta.id);
  if(!t)return;
  Object.assign(t,delta);
  sampleDownload(t);
  for(const row of rowsFor(t.id)){
    const bar=row.querySelector('.progress');
    if(!bar)continue;
    if(hasPercent(t))bar.setAttribute('aria-valuenow',t.percent);
    else bar.removeAttribute('aria-valuenow');
    bar.firstElementChild.style.width=t.percent+'%';
    row.querySelector('.status span').textContent=taskLabel(t);
    const info=row.querySelector('.transfer');
    if(info)transferDetails(t).forEach((v,i)=>info.children[i].textContent=v);
  }
}

let feed,connectTimer,retryTimer,fallbackTimer,fallbackRequest;
let live=false,paused=false;
const liveStatus=$('#liveStatus');
function stopFallback(){
  clearTimeout(fallbackTimer);
  fallbackRequest?.abort();
  fallbackRequest=null;
}
// 仅在实时连接不可用时读取旧接口。重连时丢弃还在途中的旧列表。
async function syncIfOffline(){
  if(live||paused)return;
  stopFallback();
  const request=fallbackRequest=new AbortController();
  try{
    const data=await api('tasks',undefined,request.signal);
    if(request===fallbackRequest)snapshot(data);
  }catch{
    if(request===fallbackRequest)liveStatus.textContent='暂时无法连接服务，正在重试…';
  }finally{
    if(request===fallbackRequest)fallbackTimer=setTimeout(syncIfOffline,document.hidden?15000:4000);
  }
}
function disconnect(){
  live=false;
  clearTimeout(connectTimer);
  clearTimeout(retryTimer);
  feed?.close();
  feed=null;
}
function reconnect(){
  disconnect();
  if(paused)return;
  liveStatus.hidden=false;
  liveStatus.textContent='实时连接中断，正在重连…';
  if(window.EventSource)retryTimer=setTimeout(connect,3000);
  else liveStatus.textContent='浏览器不支持实时推送，已启用定时刷新。';
  if(!fallbackRequest)syncIfOffline();
}
function connect(){
  if(feed||paused)return;
  if(!window.EventSource)return reconnect();
  const stream=feed=new EventSource(BASE+'/api/tasks/events');
  connectTimer=setTimeout(reconnect,8000);
  stream.onerror=()=>{if(feed===stream)reconnect()};
  function listen(name,handle){
    stream.addEventListener(name,e=>{
      if(feed!==stream)return;
      try{handle(JSON.parse(e.data))}catch{reconnect()}
    });
  }
  listen('snapshot',data=>{
    clearTimeout(connectTimer);
    stopFallback();
    live=true;
    liveStatus.hidden=true;
    snapshot(data);
  });
  listen('upsert',data=>upsert(data.items));
  listen('progress',progress);
}
window.addEventListener('pagehide',()=>{paused=true;disconnect();stopFallback()});
window.addEventListener('pageshow',()=>{if(paused){paused=false;connect()}});
async function taskClick(e){
  const btn=e.target.closest('button[data-action]');
  if(!btn)return;
  const cmd=btn.dataset.action;
  if(cmd==='open')return openFolder();
  const t=tasks.find(t=>t.id===btn.closest('.task')?.dataset.id);
  if(!t)return;
  if(cmd==='play')return playItem(t,true);
  if(cmd==='edit')return editTask(t);
  if(cmd==='copy')return copyText(t.host_path||t.path);
  btn.disabled=true;
  try{
    await api('task',{id:t.id,action:cmd});
    if(cmd==='retry'&&filter==='failed'){filter='active';renderTasks()}
    if(cmd==='delete'){tasks=tasks.filter(x=>x.id!==t.id);renderTasks();toast('记录已删除')}
    await syncIfOffline();
  }catch(e){toast(e.message)}
  finally{btn.disabled=false}
}
$('#recent').onclick=$('#tasksBody').onclick=taskClick;
$('#clearFailed').onclick=async()=>{
  const btn=$('#clearFailed');
  btn.disabled=true;
  try{
    const {removed}=await api('clear-failed',{});
    if(filter==='failed'){filter='all';renderTasks()}
    await syncIfOffline();
    toast('已清除 '+removed+' 条失败和取消记录');
  }catch(e){toast(e.message)}finally{btn.disabled=false}
};
$('#btnClear').onclick=()=>confirmAction('清空已结束的任务？','已完成、失败和取消的记录将被删除。音频文件及正在进行的任务会保留。','清空记录',async()=>{
  try{await api('clear',{});filter='all';renderTasks();await syncIfOffline();toast('记录已清空')}catch(e){toast(e.message)}
});
let renaming=false;
$('#btnAuto').onclick=()=>confirmAction('批量识别歌曲？','将联网匹配已完成的歌曲，并根据匹配结果修改文件名和标签。','开始识别',async()=>{
  renaming=true;
  $('#btnAuto').disabled=true;
  $('#btnAuto').textContent='识别中…';
  try{
    const res=await api('autorename',{apply:true,scan:false});
    const rows=res.items||[];
    toast(`已更新 ${rows.filter(t=>t.ok).length} 首，跳过 ${rows.filter(t=>!t.ok).length} 首`);
  }catch(e){toast(e.message)}
  finally{renaming=false;$('#btnAuto').innerHTML=icon('scan')+'批量识别';renderTasks();syncIfOffline()}
});
let editId;
function fillEditor(t){
  $('#ieTitle').value=t.title||'';
  $('#ieArtist').value=t.artist||t.author||'';
  $('#ieAlbum').value=t.album||'';
  $('#ieCover').value=t.cover||'';
}
function editTask(t){
  editId=t.id;fillEditor(t);
  $('#ieCands').replaceChildren();
  $('#editError').textContent='';
  $('#editor').showModal();
}
$('#editor').onclose=()=>{editId=null};
$('#ieGuess').onclick=async()=>{
  const id=editId;
  $('#ieGuess').disabled=true;
  $('#editError').textContent='';
  $('#ieCands').innerHTML=spin;
  try{
    const r=await api('lookup?id='+encodeURIComponent(id));
    if(id!==editId)return;
    if(!r.items?.length)throw new Error('没有找到匹配的歌曲');
    $('#ieCands').innerHTML=r.items.slice(0,8).map((c,i)=>`<button class="candidate" type="button" data-index="${i}">
      ${c.cover?`<img src="${esc(img(c.cover,false))}" alt="">`:icon('disc')}
      <span class="info"><strong>${esc(c.title)}</strong><small>${esc([c.artist,c.album,c.duration&&fmtSec(c.duration)].filter(Boolean).join(' · '))}</small></span>
      <small>${esc(c.source)}</small></button>`).join('');
    $('#ieCands').querySelectorAll('.candidate').forEach(b=>b.onclick=()=>fillEditor(r.items[b.dataset.index]));
  }catch(e){
    if(id===editId){$('#ieCands').replaceChildren();$('#editError').textContent=e.message}
  }finally{$('#ieGuess').disabled=false}
};
$('#editForm').onsubmit=async e=>{
  e.preventDefault();
  const id=editId;
  const body={id,title:$('#ieTitle').value.trim(),artist:$('#ieArtist').value.trim(),album:$('#ieAlbum').value.trim(),cover_url:$('#ieCover').value.trim()};
  if(!body.artist||!body.title){$('#editError').textContent='请填写歌手和歌名';return}
  $('#ieSave').disabled=true;
  try{
    await api('retag',body);
    if(id===editId)$('#editor').close();
    toast('歌曲信息已更新');syncIfOffline();
  }catch(e){if(id===editId)$('#editError').textContent=e.message}
  finally{$('#ieSave').disabled=false}
};
readRoute();
renderTasks();
connect();
