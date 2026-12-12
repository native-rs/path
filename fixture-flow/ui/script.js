"use strict";
const $=id=>document.getElementById(id);
const send=(cmd,args={})=>window.ipc.postMessage(JSON.stringify({cmd,...args}));
const dialog=$("dialog"),list=$("list");
const stateNames={finishing:"Завершение",queued:"В очереди",running:"Выполняется",scanning:"Подсчёт файлов",verifying:"Проверка SHA-256",paused:"На паузе",done:"Готово",failed:"Ошибка",cancelled:"Отменено",confirm:"Нужно подтверждение",conflict:"Совпадение имён"};
let model={apps:[],limit:0,draft:{sources:[]}},historyTab=false,small=false,submitting=false;
const graphs=new Map();
const fmt=(n,d=1)=>n.toLocaleString("ru-RU",{maximumFractionDigits:d});
function bytes(n){
 let i=0;
 const units=["Б","КБ","МБ","ГБ","ТБ","ПБ"];
 while(n>=1024&&i<units.length-1){n/=1024;i++}
 return fmt(n)+" "+units[i]
}
function remaining(p,speed){
 if(!speed||p.bytes>=p.total)return "";
 const s=Math.ceil((p.total-p.bytes)/speed);
 return "Осталось "+(s<60?s+" с":s<3600?Math.ceil(s/60)+" мин":fmt(s/3600)+" ч")
}
const done=j=>j.archived||["done","cancelled"].includes(j.progress.state);
const busy=j=>["running","verifying","scanning"].includes(j.progress.state);
const basename=p=>p.split(/[\\/]/).pop();
function part(type,cls,text=""){
 const el=document.createElement(type);el.className=cls;el.textContent=text;return el
}
function action(container,title,onClick,primary=false){
 const b=part("button",primary?"primary":"",title);b.onclick=onClick;container.append(b)
}
function graph(el,j){
 let history=graphs.get(j.id)||[];
 const now=Date.now();
 if(!history.length||now-history.at(-1).time>380){history.push({time:now,speed:j.speed});if(history.length>60)history.shift()}
 graphs.set(j.id,history);
 const values=history.map(x=>x.speed),max=Math.max(1,...values);
 const points=values.map((v,i)=>[600-(values.length-1-i)*10,64-56*v/max].join(",")).join(" ");
 el.querySelector("polyline").setAttribute("points",points);
 el.querySelector("polygon").setAttribute("points",(600-(values.length-1)*10)+",64 "+points+" 600,64")
}
function build(j){
 const row=part("article","");row.dataset.id=j.id;
 row.innerHTML='<div class="line"><h2></h2><span class="state"></span></div><div class="paths clip"><bdi></bdi></div><div class="stat line"><span class="number"></span><span class="muted"></span><span class="speed"></span></div><svg class="graph" viewBox="0 0 600 66" preserveAspectRatio="none" aria-hidden="true"><path d="M0 10h600M0 37h600M0 64h600" stroke="currentColor" opacity=".1"/><polygon fill="currentColor" opacity=".07"/><polyline fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" vector-effect="non-scaling-stroke"/></svg><progress max="100" aria-label="Ход операции"></progress><p class="message"></p><div class="bottom"><small></small><div class="actions"></div></div>';
 return row
}
function paint(row,j){
 const get=s=>row.querySelector(s),p=j.progress,state=p.state;
 const name=j.count>1?"Объектов · "+j.count:basename(j.source);
 get("h2").textContent=(j.mode==="move"?"Перенос · ":"Копирование · ")+name;
 get("h2").title=j.source;
 get(".state").textContent=stateNames[state]||state;
 get("bdi").textContent=j.source+"  →  "+j.destination;
 get(".paths").title=j.source+" → "+j.destination;
 row.className=state;
 const active=busy(j)||state==="paused",percent=state==="done"?100:p.total?Math.min(100,100*p.bytes/p.total):0;
 get(".stat").hidden=!active;
 get(".number").textContent=fmt(Math.floor(percent),0)+"%";
 get(".speed").textContent=state==="verifying"?"SHA-256":bytes(j.speed)+"/с";
 get(".muted").textContent=remaining(p,j.speed);
 const svg=get("svg");svg.style.display=active&&!small&&graphs.has(j.id)||active&&!small&&j.speed?"block":"none";
 if(active&&!small)graph(svg,j);
 get("progress").hidden=!active;
 get("progress").value=percent;
 get(".message").textContent=state==="confirm"?"После переноса объект исчезнет из исходной папки.":j.error;
 get(".message").hidden=!get(".message").textContent;
 let summary=active?bytes(p.bytes)+" из "+bytes(p.total):"Объектов · "+j.count;
 if(done(j))summary=(state==="done"?"Выполнено · ":"Сохранено · ")+p.completed+" / "+j.count+(p.skipped?" · Пропущено "+p.skipped:"")+" · "+new Date(j.created).toLocaleTimeString("ru",{hour:"2-digit",minute:"2-digit"});
 else if(state==="conflict")summary=j.current;
 else if(j.sender!=="native.flow")summary+=" · "+(j.sender==="native.srez"?"Срез":j.sender.charAt(7).toUpperCase()+j.sender.slice(8));
 get("small").textContent=summary;get("small").title=j.current;
 const buttons=get(".actions");
 const key=(busy(j)?"running":state)+":"+!!j.canMerge+":"+!!model.path+":"+!!j.archived;
 if(state==="conflict"&&j.canMerge)get(".message").textContent="Можно объединить папки. При совпадении имён сохранятся оба файла.";
 if(buttons.dataset.state===key)return;
 buttons.dataset.state=key;buttons.replaceChildren();
 const command=(name,act,primary=false)=>action(buttons,name,()=>send("update",{id:j.id,action:act}),primary);
 const open=()=>action(buttons,model.path?"Открыть в Path":"Открыть папку",()=>send("open",{id:j.id}));
 if(done(j)){open();return}
 if(state==="finishing")return;
 if(j.review){open();command("В историю","archive");return}
 if(model.path&&busy(j))open();
 if(busy(j)||state==="queued")command("Пауза","pause");
 if(state==="conflict"){command("Пропустить","skip");command("Сохранить оба","keep",!j.canMerge);if(j.canMerge)command("Объединить","merge",true)}
 if(["confirm","paused","failed"].includes(state))command(state==="confirm"?"Переместить":state==="failed"?"Повторить":"Продолжить","resume",true);
 command("Отменить","cancel")
}
function draw(){
 const active=model.apps.filter(j=>!done(j));
 let jobs=historyTab?model.apps.filter(done):active;
 if(small)jobs=[active.find(busy)||active[0]].filter(Boolean);
 $("active").setAttribute("aria-pressed",String(!historyTab));$("past").setAttribute("aria-pressed",String(historyTab));
 $("badge").textContent=active.length||"";
 $("clear").hidden=!historyTab||!jobs.length;
 $("limit").parentElement.hidden=historyTab;
 $("blank").hidden=jobs.length>0;
 $("emptyTitle").textContent=historyTab?"История пуста":small?"Очередь пуста":"Что передать?";
 $("hint").textContent=historyTab?"Завершённые операции появятся здесь.":"Перетащи файлы сюда или вставь их из буфера обмена.";
 $("start").hidden=historyTab;
 const keep=new Set(jobs.map(x=>x.id));
 for(const row of Array.from(list.children))if(!keep.has(row.dataset.id))row.remove();
 const rows=new Map(Array.from(list.children,x=>[x.dataset.id,x]));
 jobs.forEach((j,i)=>{
  const row=rows.get(j.id)||build(j);
  paint(row,j);if(list.children[i]!==row)list.insertBefore(row,list.children[i]||null)
 });
 $("status").textContent=model.message||(historyTab?"Последние 100 операций":active.length?"В очереди · "+active.length:"Готово к работе");
 $("limit").value=String(model.limit);
 const d=model.draft;
 $("source").textContent=d.sources.length?d.sources.join(" · "):"Ничего не выбрано";
 $("destination").textContent=d.destination||"Выбери папку назначения";
 $("submit").disabled=submitting||!d.sources.length||!d.destination;
 $("submit").textContent=$("mode").value==="move"?"Переместить":"Копировать";
 $("warning").textContent=model.message||($("mode").value==="move"?"Между дисками Flow проверит копию перед удалением исходника.":"");
}
window.render=payload=>{
 const incoming=payload.draft.offer&&payload.draft.offer!==model.draft.offer;
 model=payload;
 if(incoming){
  if(small)$("mini").click();
  $("mode").value="copy";$("policy").value="ask";
  historyTab=false;
  if(!dialog.open)dialog.showModal();
 }
 if(submitting && payload.message){
  submitting=false;
  if(!payload.draft.sources.length){dialog.close();historyTab=false}
 }
 for(const id of graphs.keys())if(!model.apps.some(j=>j.id===id&&!done(j)))graphs.delete(id);
 draw()
};
function start(cmd){
 historyTab=false;model.message="";draw();
 if(!dialog.open)dialog.showModal();
 if(cmd)send(cmd)
}
$("active").onclick=()=>{historyTab=false;draw()};
$("past").onclick=()=>{historyTab=true;draw()};
$("new").onclick=()=>start();
$("choose").onclick=()=>start("files");
$("paste").onclick=()=>start("paste");
$("mini").onclick=()=>{
 small=!small;historyTab=false;
 document.body.classList.toggle("small",small);
 $("mini").title=small?"Развернуть":"Поверх окон";$("mini").setAttribute("aria-label",$("mini").title);
 send("compact",{enabled:small});draw()
};
$("limit").onchange=()=>send("limit",{value:Number($("limit").value)});
$("clear").onclick=()=>send("clear");
$("close").onclick=$("back").onclick=()=>dialog.close();
dialog.onclose=()=>{submitting=false;$("mode").value="copy";$("policy").value="ask";send("reset")};
$("files").onclick=()=>send("files");
$("folder").onclick=()=>send("folder");
$("insert").onclick=()=>send("paste");
$("dest").onclick=()=>send("destination");
$("mode").onchange=()=>{model.message="";draw()};
$("submit").onclick=()=>{if(submitting)return;submitting=true;$("submit").disabled=true;send("submit",{mode:$("mode").value,conflict:$("policy").value})};
document.onkeydown=e=>{
 if(e.ctrlKey&&!e.repeat&&e.code==="KeyV"){e.preventDefault();start("paste")}
 if(e.ctrlKey&&!e.repeat&&e.code==="KeyN"){e.preventDefault();start()}
};
send("refresh");
