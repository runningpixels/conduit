/// The motion runtime: Conduit-owned, plain ES5 source injected into a motion
/// artifact's frame (`assembleArtifactDoc`) before any of the page's markup.
///
/// It makes the page a pure function of one number, the time `t`, so the
/// player can scrub it and an export can render frame `i` at `t = i / fps`
/// and get exactly what the reader saw:
///
/// - **Virtual clock.** `performance.now`, `Date.now`, `new Date()`,
///   `requestAnimationFrame` and `setTimeout`/`setInterval` run on a clock the
///   host moves; `Math.random` is seeded. Timers and frame callbacks fire as
///   the clock passes them (forward, one frame step at a time).
/// - **CSS and Web Animations are pinned.** On every seek each animation from
///   `document.getAnimations()` is paused and set to its time: ordinary
///   `@keyframes`, transitions and `element.animate()` become frame-exact.
///   Animations inside a scene count from the scene's start.
/// - **Scenes.** `<section data-scene="id" data-duration="3">` layers are
///   shown one at a time (optionally crossfading/sliding in) and carry
///   `--t` (seconds into the scene) and `--p` (0..1) for `calc()`.
/// - **Helpers** on `window.motion`, all pure functions of `t`.
/// - **Stage.** The body is the fixed stage (from the header), scaled to fit
///   the frame and letterboxed; at stage size (an export) the scale is 1.
///
/// Protocol (host ↔ frame, `motionMessages.ts`): the host sends
/// `conduit:motion/hello` and `conduit:motion/seek {id, t}`; the frame posts
/// `conduit:motion/info` (duration, fps, size, scenes) once its scenes are
/// known (and again if they change), and `conduit:motion/ready {id, t,
/// stateful}` once the frame at `t` is painted. `stateful` says the page used
/// timers or frame callbacks, whose effects can't be rewound: the host
/// reloads the frame before a backward seek. `window.__conduitMotion.seek(t)`
/// is the same seek for an export driving the page directly.

import { MOTION_MAX_DURATION_S, type MotionMeta } from './motionMeta';
import { MOTION_MESSAGE } from './motionMessages';

export function buildMotionRuntimeScript(meta: MotionMeta): string {
  const config = JSON.stringify({
    w: meta.width,
    h: meta.height,
    fps: meta.fps,
    seed: meta.seed,
    duration: meta.duration,
    poster: meta.poster,
    types: MOTION_MESSAGE,
  });
  return `(function(){
var C=${config};
var W=window, D=document, TY=C.types;
/* The browser's own functions, kept from the first install: a document
   rewritten in place (document.write) runs this again on the same window,
   where the globals are already ours and would wait on themselves forever. */
var N=W.__conduitMotionNative||(W.__conduitMotionNative={raf:W.requestAnimationFrame.bind(W),setTimeout:W.setTimeout.bind(W),Date:W.Date,now:W.performance.now.bind(W.performance)});
var natRaf=N.raf;
var natSetTimeout=N.setTimeout;
var NatDate=N.Date, epoch=NatDate.now();
var T=0;            /* the clock, in seconds */
var stateful=false; /* the page used timers or frame callbacks */
var hostAttached=false;

/* ── seeded random ─────────────────────────────────────────────── */
var rs=C.seed>>>0||1;
function rand(){rs=(rs+0x6D2B79F5)>>>0;var t=rs;t=Math.imul(t^(t>>>15),t|1);t^=t+Math.imul(t^(t>>>7),t|61);return((t^(t>>>14))>>>0)/4294967296;}
Math.random=rand;
function hashRand(i){var t=((i|0)*2654435761+C.seed*97)>>>0;t=Math.imul(t^(t>>>15),t|1);t^=t+Math.imul(t^(t>>>7),t|61);return((t^(t>>>14))>>>0)/4294967296;}

/* ── virtual clock ─────────────────────────────────────────────── */
var nowMs=function(){return T*1000;};
try{W.performance.now=nowMs;}catch(e){}
function VDate(a,b,c,d,e,f,g){
  var n=arguments.length,r;
  if(n===0)r=new NatDate(epoch+T*1000);
  else if(n===1)r=new NatDate(a);
  else r=new NatDate(a,b,n>2?c:1,n>3?d:0,n>4?e:0,n>5?f:0,n>6?g:0);
  if(!(this instanceof VDate))return r.toString();
  return r;
}
VDate.prototype=NatDate.prototype;
VDate.now=function(){return epoch+T*1000;};
VDate.parse=NatDate.parse;VDate.UTC=NatDate.UTC;
W.Date=VDate;

var timers=[],timerSeq=1,rafs=[],rafSeq=1,flushQueued=false;
function flushDue(){flushQueued=false;fireTimers(T);}
function queueFlush(){if(!flushQueued){flushQueued=true;natSetTimeout(flushDue,0);}}
function addTimer(fn,ms,args,interval){
  stateful=true;
  var id=timerSeq++;var delay=Math.max(0,Number(ms)||0);
  timers.push({id:id,due:T*1000+delay,fn:fn,args:args,every:interval?Math.max(1,delay):0});
  if(delay===0||!hostAttached)queueFlush();
  return id;
}
W.setTimeout=function(fn,ms){return addTimer(fn,ms,Array.prototype.slice.call(arguments,2),false);};
W.setInterval=function(fn,ms){return addTimer(fn,ms,Array.prototype.slice.call(arguments,2),true);};
W.clearTimeout=W.clearInterval=function(id){for(var i=0;i<timers.length;i++){if(timers[i].id===id){timers.splice(i,1);return;}}};
W.requestAnimationFrame=function(fn){stateful=true;var id=rafSeq++;rafs.push({id:id,fn:fn});return id;};
W.cancelAnimationFrame=function(id){for(var i=0;i<rafs.length;i++){if(rafs[i].id===id){rafs.splice(i,1);return;}}};

function call(fn,args,arg){
  try{if(typeof fn==='function')fn.apply(W,args||[arg]);else if(typeof fn==='string')(0,eval)(fn);}
  catch(e){natSetTimeout(function(){throw e;},0);}
}
function fireTimers(untilS){
  var until=untilS*1000,guard=0;
  while(guard++<10000){
    var next=null;
    for(var i=0;i<timers.length;i++){if(timers[i].due<=until&&(!next||timers[i].due<next.due))next=timers[i];}
    if(!next)return;
    if(next.every){next.due+=next.every;}else{timers.splice(timers.indexOf(next),1);}
    call(next.fn,next.args);
  }
}
function fireRafs(){
  if(!rafs.length)return;
  var batch=rafs;rafs=[];
  for(var i=0;i<batch.length;i++)call(batch[i].fn,null,T*1000);
}
/* Move the clock forward to t: frame by frame when the page has timers or
   frame callbacks (so their effects accumulate as in real playback), else in
   one step. */
function advance(t){
  if(t<=T){T=t;fireTimers(T);return;}
  if(!stateful){T=t;return;}
  /* Whole frame numbers, so frame k is exactly k/fps (no drift from adding). */
  var f=Math.floor(T*C.fps+1e-6),last=Math.ceil(t*C.fps-1e-6);
  while(f<last){
    f++;
    T=Math.min(t,f/C.fps);
    fireTimers(T);fireRafs();
  }
  T=t;
}

/* ── stage ─────────────────────────────────────────────────────── */
var css=D.createElement('style');
/* !important: the page's own html/body/section rules must not move the stage. */
css.textContent='html{width:100%!important;height:100%!important;overflow:hidden!important;background:#000}'+
  'html body{position:relative!important;margin:0!important;width:'+C.w+'px!important;height:'+C.h+'px!important;'+
  'min-width:0!important;min-height:0!important;max-width:none!important;max-height:none!important;'+
  'overflow:hidden!important;transform-origin:0 0!important}'+
  '[data-scene]{position:absolute!important;inset:0;box-sizing:border-box}'+
  '[data-scene]:not([data-active]){visibility:hidden!important}';
(D.head||D.documentElement).appendChild(css);
function fit(){
  var b=D.body;if(!b)return;
  var vw=W.innerWidth||C.w,vh=W.innerHeight||C.h;
  var s=Math.min(vw/C.w,vh/C.h);if(!(s>0))s=1;
  if(Math.abs(s-1)<1e-4&&vw===C.w&&vh===C.h){b.style.transform='';return;}
  b.style.transform='translate('+((vw-C.w*s)/2)+'px,'+((vh-C.h*s)/2)+'px) scale('+s+')';
}
W.addEventListener('resize',fit);

/* ── scenes ────────────────────────────────────────────────────── */
var scenes=[],sceneKey='';
function num(v,d){var n=parseFloat(v);return isFinite(n)?n:d;}
function readScenes(){
  var els=D.querySelectorAll('[data-scene]'),list=[],start=0,key='';
  for(var i=0;i<els.length;i++){
    var el=els[i],dur=Math.min(60,Math.max(0.1,num(el.getAttribute('data-duration'),3)));
    var tr=(el.getAttribute('data-transition')||'').toLowerCase();
    var td=Math.min(dur,Math.max(0,num(el.getAttribute('data-transition-duration'),0.5)));
    var id=el.getAttribute('data-scene')||('scene-'+(i+1));
    list.push({el:el,id:id,label:el.getAttribute('data-label')||'',start:start,duration:dur,transition:tr,td:tr?td:0});
    key+=id+':'+dur+';';start+=dur;
  }
  var changed=key!==sceneKey;scenes=list;sceneKey=key;return changed;
}
function duration(){
  if(scenes.length){var last=scenes[scenes.length-1];return Math.min(${MOTION_MAX_DURATION_S},last.start+last.duration);}
  return C.duration;
}
function sceneAt(t){
  for(var i=0;i<scenes.length;i++){var s=scenes[i];if(t<s.start+s.duration||i===scenes.length-1)return i;}
  return -1;
}
function applyScenes(t){
  var root=D.documentElement,total=duration();
  root.style.setProperty('--time',String(t));
  root.style.setProperty('--progress',String(total>0?Math.min(1,t/total):0));
  if(!scenes.length)return;
  var cur=sceneAt(t);
  for(var i=0;i<scenes.length;i++){
    var s=scenes[i],local=t-s.start,p=Math.max(0,Math.min(1,local/s.duration));
    s.el.style.setProperty('--t',String(Math.max(0,Math.min(s.duration,local))));
    s.el.style.setProperty('--p',String(p));
    var on=i===cur,prev=false;
    if(i===cur-1){var n=scenes[cur];prev=n.td>0&&(t-n.start)<n.td;}
    if(on||prev)s.el.setAttribute('data-active','');else s.el.removeAttribute('data-active');
    s.el.style.zIndex=on?'2':(prev?'1':'');
    var o='',tf='';
    if(on&&s.td>0&&local<s.td){
      var k=Math.max(0,local/s.td);
      if(s.transition==='fade')o=String(k);
      else if(s.transition==='slide')tf='translateX('+((1-k)*100)+'%)';
      else if(s.transition==='zoom'){o=String(k);tf='scale('+(0.92+0.08*k)+')';}
    }
    s.el.style.opacity=o;s.el.style.transform=tf;
  }
}
function sceneStartOf(node){
  while(node&&node.nodeType===1){if(node.hasAttribute('data-scene')){for(var i=0;i<scenes.length;i++)if(scenes[i].el===node)return scenes[i].start;return 0;}node=node.parentNode;}
  return null;
}

/* ── pinning CSS / Web Animations ──────────────────────────────── */
function pin(t){
  if(!D.getAnimations)return;
  var list=D.getAnimations();
  for(var i=0;i<list.length;i++){
    var a=list[i];
    try{
      if(a.__cmStart==null){
        /* Inside a scene: counts from the scene's start. Elsewhere: from the
           moment it first exists (0 for everything on the page at load, since
           boot pins at t=0; a class added later starts when it was added). */
        var target=a.effect&&a.effect.target;
        var s=target?sceneStartOf(target.nodeType===1?target:target.parentNode):null;
        a.__cmStart=s!=null?s:T;
        a.__cmScene=s!=null;
      }
      if(a.__cmScene){var ss=sceneStartOf(a.effect.target);if(ss!=null)a.__cmStart=ss;}
      if(a.playState!=='paused')a.pause();
      a.currentTime=Math.max(0,(t-a.__cmStart)*1000);
    }catch(e){}
  }
}

/* ── media ─────────────────────────────────────────────────────── */
function seekMedia(t){
  var waits=[],vids=D.querySelectorAll('video');
  for(var i=0;i<vids.length;i++){
    var v=vids[i];
    try{
      v.muted=true;if(!v.paused)v.pause();
      var st=sceneStartOf(v),local=Math.max(0,t-(st||0)),dur=v.duration;
      if(isFinite(dur)&&dur>0)local=v.loop?local%dur:Math.min(local,dur);
      if(Math.abs(v.currentTime-local)>0.0005){
        waits.push(new Promise(function(res){var vv=v;var done=function(){vv.removeEventListener('seeked',done);res();};vv.addEventListener('seeked',done);natSetTimeout(done,1500);}));
        v.currentTime=local;
      }
    }catch(e){}
  }
  return waits;
}
function imagesReady(){
  var waits=[],imgs=D.images;
  for(var i=0;i<imgs.length;i++){var im=imgs[i];if(!im.complete&&im.decode)waits.push(im.decode().catch(function(){}));}
  return waits;
}

/* ── helpers: window.motion ────────────────────────────────────── */
var renderers=[];
function clamp01(x){return x<0?0:x>1?1:x;}
var ease={
  linear:function(x){return x;},
  'in':function(x){return x*x*x;},
  out:function(x){return 1-Math.pow(1-x,3);},
  inOut:function(x){return x<0.5?4*x*x*x:1-Math.pow(-2*x+2,3)/2;},
  back:function(x){var c1=1.70158,c3=c1+1;return 1+c3*Math.pow(x-1,3)+c1*Math.pow(x-1,2);},
  spring:function(x){return x>=1?1:1-Math.exp(-6*x)*Math.cos(12*x);}
};
function easeFn(e){return typeof e==='function'?e:(ease[e]||ease.linear);}
function interpolate(t,input,output,opts){
  opts=opts||{};var e=easeFn(opts.ease),n=Math.min(input.length,output.length),clampIt=opts.clamp!==false;
  if(n<2)return output[0];
  var i=0;while(i<n-2&&t>input[i+1])i++;
  var a=input[i],b=input[i+1],k=b===a?1:(t-a)/(b-a);
  if(clampIt)k=clamp01(k);
  return output[i]+(output[i+1]-output[i])*e(k);
}
function sceneInfo(id){
  for(var i=0;i<scenes.length;i++){
    if(scenes[i].id===id){var s=scenes[i];return{id:s.id,start:s.start,end:s.start+s.duration,duration:s.duration,
      local:function(t){return Math.max(0,Math.min(s.duration,(t==null?T:t)-s.start));},
      progress:function(t){return clamp01(((t==null?T:t)-s.start)/s.duration);}};}
  }
  return null;
}
function resolveRange(range){
  if(typeof range==='string'){var s=sceneInfo(range);return s?[s.start,s.end]:[0,duration()];}
  return range||[0,duration()];
}
function el(x){return typeof x==='string'?D.querySelector(x):x;}
var motion={
  get time(){return T;},
  get duration(){return duration();},
  fps:C.fps,width:C.w,height:C.h,
  ease:ease,interpolate:interpolate,
  on:function(fn){if(typeof fn==='function'){renderers.push(fn);try{fn(T,info());}catch(e){natSetTimeout(function(){throw e;},0);}}},
  scene:sceneInfo,
  stagger:function(i,step,start){return(start||0)+i*(step==null?0.1:step);},
  random:hashRand,
  progress:function(range,t,e){var r=resolveRange(range);return easeFn(e)(clamp01((((t==null)?T:t)-r[0])/((r[1]-r[0])||1)));},
  countUp:function(target,from,to,range,format){
    var node=el(target);if(!node)return;
    var lang=D.documentElement.lang||undefined;
    motion.on(function(t){
      var v=interpolate(t,resolveRange(range),[from,to],{ease:'out'});
      node.textContent=typeof format==='function'?format(v):
        (format&&typeof format==='object'?v.toLocaleString(lang,format):Math.round(v).toLocaleString(lang));
    });
  },
  typewriter:function(target,text,range){
    var node=el(target);if(!node)return;var full=text==null?node.textContent:String(text);
    motion.on(function(t){node.textContent=full.slice(0,Math.round(interpolate(t,resolveRange(range),[0,full.length])));});
  },
  draw:function(target,range){
    var node=el(target);if(!node||!node.getTotalLength)return;var len=node.getTotalLength();
    node.style.strokeDasharray=String(len);
    motion.on(function(t){node.style.strokeDashoffset=String(len*(1-interpolate(t,resolveRange(range),[0,1],{ease:'inOut'})));});
  }
};
W.motion=motion;

/* ── seek ──────────────────────────────────────────────────────── */
function info(){
  var list=[];
  for(var i=0;i<scenes.length;i++)list.push({id:scenes[i].id,label:scenes[i].label,start:scenes[i].start,duration:scenes[i].duration});
  return{duration:duration(),fps:C.fps,width:C.w,height:C.h,poster:Math.min(C.poster,duration()),scenes:list};
}
function postInfo(){if(W.parent!==W)W.parent.postMessage({type:TY.info,info:info()},'*');}
function render(t){
  if(readScenes())postInfo();
  applyScenes(t);
  for(var i=0;i<renderers.length;i++){try{renderers[i](t,info());}catch(e){natSetTimeout(function(){throw e;},0);}}
  pin(t);
}
function settle(waits){
  var fonts=D.fonts&&D.fonts.ready?D.fonts.ready.catch(function(){}):null;
  if(fonts)waits.push(fonts);
  return Promise.all(waits).then(function(){
    return new Promise(function(res){
      var done=false,fin=function(){if(!done){done=true;res();}};
      natRaf(function(){natRaf(fin);});
      natSetTimeout(fin,250); /* a hidden frame gets no frame callbacks */
    });
  });
}
var chain=Promise.resolve();
function seek(t){
  t=Math.max(0,Math.min(duration(),Number(t)||0));
  var run=function(){
    advance(t);render(t);
    return settle(seekMedia(t).concat(imagesReady())).then(function(){render(T);return T;});
  };
  chain=chain.then(run,run);
  return chain;
}
W.__conduitMotion={seek:seek,info:info,get stateful(){return stateful;}};

W.addEventListener('message',function(e){
  if(e.source!==W.parent)return;
  var d=e.data;if(!d||typeof d!=='object')return;
  if(d.type===TY.hello){hostAttached=true;readScenes();postInfo();return;}
  if(d.type===TY.seek&&typeof d.t==='number'){
    hostAttached=true;var id=d.id;
    seek(d.t).then(function(t){W.parent.postMessage({type:TY.ready,id:id,t:t,stateful:stateful},'*');});
  }
});
function boot(){fit();readScenes();render(T);postInfo();}
if(D.readyState==='loading')D.addEventListener('DOMContentLoaded',boot);else natSetTimeout(boot,0);
})();`;
}
