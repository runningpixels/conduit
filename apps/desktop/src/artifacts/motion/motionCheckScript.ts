/// The in-frame half of the animation check (`motionCheck.ts`): what the
/// frame measures, and the reply it posts. No imports, so a browser test can
/// load it on its own.

export const MOTION_CHECK_MESSAGE = {
  check: 'conduit:motion/check',
  checked: 'conduit:motion/checked',
} as const;

/** What the frame reports about the current moment. */
export interface MotionMoment {
  /** Text (first 60 characters) that is partly on the stage and partly off it. */
  outside: string[];
  /** Visible text runs and pictures (SVG, images, canvas, video, shapes) on the stage. */
  visible: number;
  /** A hash of what is on the stage: positions, opacity and text. */
  sig: string;
}

/// Injected after the motion runtime. Answers `check` with the current moment.
/// ES5, like the runtime: it runs inside the artifact's frame.
export const MOTION_CHECK_SCRIPT = `(function(){
var W=window,D=document,TY=${JSON.stringify(MOTION_CHECK_MESSAGE)};
var EDGE=4,MAX_ELEMENTS=4000;
function opacity(el){
  var o=1;
  while(el&&el.nodeType===1){
    var cs=W.getComputedStyle(el);
    if(cs.display==='none')return 0;
    o*=parseFloat(cs.opacity);if(!(o>=0.05))return 0;
    el=el.parentElement;
  }
  return o;
}
function shown(el){return W.getComputedStyle(el).visibility==='visible'&&opacity(el)>=0.05;}
function hash(s){var h=5381;for(var i=0;i<s.length;i++)h=((h<<5)+h+s.charCodeAt(i))|0;return String(h>>>0);}
function moment(){
  var info=W.__conduitMotion.info(),SW=info.width,SH=info.height;
  var body=D.body,b=body.getBoundingClientRect(),s=b.width/SW;if(!(s>0))s=1;
  function stage(r){return{l:(r.left-b.left)/s,t:(r.top-b.top)/s,r:(r.right-b.left)/s,b:(r.bottom-b.top)/s};}
  function onStage(q){return q.r>0&&q.b>0&&q.l<SW&&q.t<SH;}
  function past(q){return q.l<-EDGE||q.t<-EDGE||q.r>SW+EDGE||q.b>SH+EDGE;}
  var outside=[],visible=0,sig=[];
  var walker=D.createTreeWalker(body,4,null),node;
  while((node=walker.nextNode())){
    var text=node.nodeValue.replace(/\\s+/g,' ').trim();if(!text)continue;
    var el=node.parentElement;if(!el||/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE)$/.test(el.tagName))continue;
    if(!shown(el))continue;
    var range=D.createRange();range.selectNodeContents(node);
    var rects=range.getClientRects(),cut=false,seen=false;
    for(var i=0;i<rects.length;i++){
      var r=rects[i];if(r.width<1||r.height<1)continue;
      var q=stage(r);if(!onStage(q))continue;
      seen=true;if(past(q))cut=true;
      sig.push(Math.round(q.l)+','+Math.round(q.t));
    }
    if(seen){visible++;sig.push(text+'@'+Math.round(opacity(el)*20));}
    if(cut&&outside.length<20)outside.push(text.slice(0,60));
  }
  var all=body.getElementsByTagName('*'),n=Math.min(all.length,MAX_ELEMENTS);
  for(var j=0;j<n;j++){
    var e=all[j],tag=e.tagName.toUpperCase();
    if(/^(SCRIPT|STYLE|NOSCRIPT|TEMPLATE|SECTION)$/.test(tag))continue;
    var pic=/^(SVG|IMG|CANVAS|VIDEO)$/.test(tag);
    if(!pic){
      var cs=W.getComputedStyle(e),bg=cs.backgroundColor;
      var painted=cs.backgroundImage!=='none'||(bg&&bg!=='transparent'&&!/,\\s*0\\)$/.test(bg))||parseFloat(cs.borderTopWidth)>0;
      if(!painted)continue;
    }
    var er=e.getBoundingClientRect();if(er.width<2||er.height<2)continue;
    var eq=stage(er);if(!onStage(eq))continue;
    /* A full-bleed background is the stage, not something on it. */
    if(!pic&&(eq.r-eq.l)*(eq.b-eq.t)>=0.9*SW*SH)continue;
    if(!shown(e))continue;
    visible++;
    sig.push(tag+':'+Math.round(eq.l)+','+Math.round(eq.t)+','+Math.round(eq.r-eq.l)+','+Math.round(eq.b-eq.t)+'@'+Math.round(opacity(e)*20));
  }
  return{outside:outside,visible:visible,sig:hash(sig.join('|'))};
}
W.addEventListener('message',function(e){
  if(e.source!==W.parent)return;
  var d=e.data;if(!d||d.type!==TY.check||typeof d.id!=='number')return;
  var reply;try{reply=moment();}catch(err){reply=null;}
  W.parent.postMessage({type:TY.checked,id:d.id,moment:reply},'*');
});
})();`;

/** Validates a `checked` reply; anything else (or a malformed one) is null. */
export function parseMotionMoment(data: unknown): { id: number; moment: MotionMoment | null } | null {
  if (!data || typeof data !== 'object') return null;
  const d = data as Record<string, unknown>;
  if (d.type !== MOTION_CHECK_MESSAGE.checked || typeof d.id !== 'number') return null;
  const m = d.moment as Record<string, unknown> | null;
  if (!m || typeof m !== 'object') return { id: d.id, moment: null };
  const outside = Array.isArray(m.outside)
    ? m.outside.filter((x): x is string => typeof x === 'string').slice(0, 20).map((x) => x.slice(0, 60))
    : [];
  const visible = typeof m.visible === 'number' && Number.isFinite(m.visible) ? m.visible : 0;
  const sig = typeof m.sig === 'string' ? m.sig.slice(0, 40) : '';
  return { id: d.id, moment: { outside, visible, sig } };
}
