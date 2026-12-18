/// `window.conduit` — the page bridge (ADR-012). Storage is its first
/// namespace; later ones (model access, launch inputs) join the same
/// envelope without changing it.
///
/// The page never gets its own storage: every call is a message to the host,
/// which supplies the principal (`artifact:<id>` or `app:<id>`) and asks Rust,
/// which owns the limits. `window.conduit` lives in the page's own realm, so a
/// hostile page could reassign or wrap it — that only affects the page
/// itself; the boundary is Rust re-checking every call by principal.
///
/// Declared with `<meta name="conduit-capability" content="storage — why">`
/// (`declaredCapabilities` in `./networkHosts`); without it the bridge script
/// is never injected and `window.conduit` stays undefined.

export const PAGE_BRIDGE_MESSAGE_TYPE = 'conduit:bridge/v2';

/// Error codes Rust returns for a bridge call, from the `code:` prefix on its
/// `Err(String)` (see `ipc/client.ts`'s `bridgeErrorFromIpc`). `not_granted`
/// and `timeout` are page-model-access-only (ADR-014); storage never returns
/// them.
export type BridgeErrorCode = 'invalid' | 'quota' | 'unavailable' | 'rate_limited' | 'not_granted' | 'timeout';

export type PageBridgeMethod =
  | 'storage.get'
  | 'storage.set'
  | 'storage.delete'
  | 'storage.keys'
  | 'llm.complete'
  | 'os.notify'
  | 'os.setAlwaysOnTop'
  | 'os.registerShortcut'
  | 'os.unregisterShortcut'
  | 'os.setTray'
  | 'os.removeTray';

/// The OS abilities a saved app may declare (installable apps phase 3). They
/// work only in the app's own window, each asked for on first use.
export const OS_CAPABILITIES = ['notify', 'shortcut', 'float', 'tray'] as const;
export type OsCapabilityName = (typeof OS_CAPABILITIES)[number];

/// Which ability an `os.*` method needs; `null` for one that never does
/// (turning always-on-top off, removing the tray, releasing a shortcut).
export function osCapabilityFor(method: PageBridgeMethod, params: unknown): OsCapabilityName | null {
  switch (method) {
    case 'os.notify':
      return 'notify';
    case 'os.setAlwaysOnTop':
      return (params as { on?: unknown } | null)?.on === true ? 'float' : null;
    case 'os.registerShortcut':
      return 'shortcut';
    case 'os.setTray':
      return 'tray';
    default:
      return null;
  }
}

/// Something the OS did for the app, as the host forwards it to the page.
export type PageOsEvent = { kind: 'shortcut'; accelerator: string } | { kind: 'trayClick' };

const PAGE_BRIDGE_METHODS: ReadonlySet<string> = new Set<PageBridgeMethod>([
  'storage.get',
  'storage.set',
  'storage.delete',
  'storage.keys',
  'llm.complete',
  'os.notify',
  'os.setAlwaysOnTop',
  'os.registerShortcut',
  'os.unregisterShortcut',
  'os.setTray',
  'os.removeTray',
]);

/// A page's `window.conduit.llm.complete()` request (ADR-014): text in, text
/// out, no tools, no history. `system` and `json` are optional; `maxTokens`
/// is optional and capped by Rust (default 1024, max 2048).
export interface PageLlmCompleteParams {
  prompt: string;
  system?: string;
  maxTokens?: number;
  json?: boolean;
  /// Which of an app's model mappings answers (`quick` is for short, cheap
  /// calls). Ignored by Rust for pages in a chat.
  slot?: 'default' | 'quick';
}

/// A validated request from the frame. Untrusted until parsed: the page can
/// post anything, so every field is checked before Rust ever sees it.
export type PageBridgeRequest =
  | { id: string; method: 'storage.get'; params: { key: string } }
  | { id: string; method: 'storage.set'; params: { key: string; value: unknown } }
  | { id: string; method: 'storage.delete'; params: { key: string } }
  | { id: string; method: 'storage.keys'; params: { prefix?: string } }
  | { id: string; method: 'llm.complete'; params: PageLlmCompleteParams }
  | { id: string; method: 'os.notify'; params: { title: string; body: string } }
  | { id: string; method: 'os.setAlwaysOnTop'; params: { on: boolean } }
  | { id: string; method: 'os.registerShortcut' | 'os.unregisterShortcut'; params: { accelerator: string } }
  | { id: string; method: 'os.setTray'; params: { tooltip: string } }
  | { id: string; method: 'os.removeTray'; params: Record<string, never> };

export type PageBridgeOutcome =
  | { ok: true; result: unknown }
  | { ok: false; error: { code: BridgeErrorCode; message: string } };

/// Handles a page's bridge calls; provided by the view that rendered the page
/// (the document panel for an artifact, the app view for a saved app), which
/// alone knows the principal.
export type PageBridgeHandler = (
  method: PageBridgeMethod,
  params: unknown,
) => Promise<PageBridgeOutcome>;

/// JSON for embedding inside an inline `<script>`: `<` is escaped so a value
/// like `"</script>"` can't end the element, and U+2028/U+2029 are escaped
/// because older engines reject them inside string literals.
export function scriptSafeJson(value: unknown): string {
  return JSON.stringify(value)
    .replace(/</g, '\\u003c')
    .replace(/\u2028/g, '\\u2028')
    .replace(/\u2029/g, '\\u2029');
}

/// The in-frame script: defines `window.conduit`, frozen, with a `storage`
/// namespace only when `'storage'` is among `capabilities`, an `llm`
/// namespace only when `'llm'` is (ADR-014), and an `inputs` getter only when
/// `inputs` is non-null (ADR-013) — independent of `capabilities`, since a
/// page can declare launch inputs without declaring any capability at all.
/// Each call posts `{ type, id, method, params }` to `parent` and
/// resolves/rejects on the matching `{ type, id, ok, result | error }` reply;
/// replies from anywhere but `parent` are ignored. `storage.set` validates
/// the value is JSON-serializable *in the page* before posting anything — a
/// value that isn't (a function, a circular reference, a bigint) rejects with
/// `invalid` locally, the same code Rust would have used, without a round
/// trip. `llm.complete` similarly rejects locally with `invalid` when
/// `prompt` isn't a non-empty string, before anything is posted; `system`,
/// `maxTokens` and `json` are forwarded only when the page gave them, so Rust
/// sees its own defaults rather than an explicit `undefined`.
///
/// `inputs`, when given, seeds `window.conduit.inputs` with a frozen copy of
/// those values (`Object.defineProperty`'d before the whole object is
/// frozen, so the getter itself survives the freeze). A later `{ type,
/// event: 'inputs-changed', inputs }` message from `parent` swaps the
/// current values and dispatches `new CustomEvent('conduit:inputs-changed',
/// { detail: inputs })` on `window` — the page's only way to learn a value
/// changed, since `window.conduit` itself stays the same frozen object.

export function buildPageBridgeScript(capabilities: string[], inputs?: Record<string, unknown> | null): string {
  const hasStorage = capabilities.includes('storage');
  const hasLlm = capabilities.includes('llm');
  const hasInputs = inputs != null;
  const os = {
    notify: capabilities.includes('notify'),
    shortcut: capabilities.includes('shortcut'),
    float: capabilities.includes('float'),
    tray: capabilities.includes('tray'),
  };
  const hasOs = os.notify || os.shortcut || os.float || os.tray;
  const capsLiteral = JSON.stringify(capabilities);
  const inputsLiteral = hasInputs ? scriptSafeJson(inputs) : 'null';
  return (
    `(function(){var TYPE='${PAGE_BRIDGE_MESSAGE_TYPE}';var seq=0,pending={};` +
    `function call(method,params){return new Promise(function(resolve,reject){` +
    `var id='b'+(++seq);pending[id]={resolve:resolve,reject:reject};` +
    `parent.postMessage({type:TYPE,id:id,method:method,params:params},'*');});}` +
    (hasInputs ? `var currentInputs=${inputsLiteral};` : '') +
    `window.addEventListener('message',function(e){if(e.source!==parent)return;var d=e.data;` +
    `if(!d||d.type!==TYPE)return;` +
    (hasInputs
      ? `if(d.event==='inputs-changed'){currentInputs=d.inputs||{};` +
        `window.dispatchEvent(new CustomEvent('conduit:inputs-changed',{detail:currentInputs}));return;}`
      : '') +
    (hasOs
      ? `if(d.event==='os'){var o=d.detail||{};` +
        `if(o.kind==='shortcut')window.dispatchEvent(new CustomEvent('conduit:shortcut',{detail:{accelerator:o.accelerator}}));` +
        `else if(o.kind==='trayClick')window.dispatchEvent(new CustomEvent('conduit:tray-click'));return;}`
      : '') +
    `var p=pending[d.id];if(!p)return;delete pending[d.id];` +
    `if(d.ok){p.resolve(d.result);return;}` +
    `var info=d.error||{};var err=new Error(info.message||'Storage error.');` +
    `if(info.code)err.code=info.code;p.reject(err);});` +
    (hasStorage
      ? `var storage=Object.freeze({` +
        `get:function(key){return call('storage.get',{key:key});},` +
        `set:function(key,value){var json;try{json=JSON.stringify(value);}catch(e){json=undefined;}` +
        `if(json===undefined){var err=new Error('This value cannot be stored: it is not JSON-serializable.');` +
        `err.code='invalid';return Promise.reject(err);}` +
        `return call('storage.set',{key:key,value:value});},` +
        `'delete':function(key){return call('storage.delete',{key:key});},` +
        `keys:function(prefix){return call('storage.keys',{prefix:prefix});}` +
        `});`
      : '') +
    (hasLlm
      ? `var llm=Object.freeze({` +
        `complete:function(req){req=req||{};` +
        `if(typeof req.prompt!=='string'||req.prompt.length===0){` +
        `var err=new Error('prompt must be a non-empty string.');err.code='invalid';return Promise.reject(err);}` +
        `var params={prompt:req.prompt};` +
        `if(req.system!==undefined)params.system=req.system;` +
        `if(req.maxTokens!==undefined)params.maxTokens=req.maxTokens;` +
        `if(req.json!==undefined)params.json=req.json;` +
        `if(req.slot!==undefined){if(req.slot!=='default'&&req.slot!=='quick'){` +
        `var serr=new Error("slot must be 'default' or 'quick'.");serr.code='invalid';return Promise.reject(serr);}` +
        `params.slot=req.slot;}` +
        `return call('llm.complete',params);}` +
        `});`
      : '') +
    (hasOs
      ? `var os=Object.freeze({` +
        (os.notify
          ? `notify:function(title,body){if(title&&typeof title==='object'){body=title.body;title=title.title;}` +
            `if(typeof title!=='string'||title.length===0){var err=new Error('A notification needs a title.');` +
            `err.code='invalid';return Promise.reject(err);}` +
            `return call('os.notify',{title:title,body:typeof body==='string'?body:''});},`
          : '') +
        (os.float
          ? `window:Object.freeze({setAlwaysOnTop:function(on){return call('os.setAlwaysOnTop',{on:on===true});}}),`
          : '') +
        (os.shortcut
          ? `shortcuts:Object.freeze({register:function(a){return call('os.registerShortcut',{accelerator:String(a)});},` +
            `unregister:function(a){return call('os.unregisterShortcut',{accelerator:String(a)});}}),`
          : '') +
        (os.tray
          ? `tray:Object.freeze({set:function(o){o=o||{};return call('os.setTray',{tooltip:typeof o.tooltip==='string'?o.tooltip:''});},` +
            `remove:function(){return call('os.removeTray',{});}}),`
          : '') +
        `});`
      : '') +
    `var conduit={version:2,capabilities:${capsLiteral}` +
    (hasStorage ? `,storage:storage` : '') +
    (hasLlm ? `,llm:llm` : '') +
    (hasOs ? `,os:os` : '') +
    `};` +
    (hasInputs
      ? `Object.defineProperty(conduit,'inputs',{enumerable:true,get:function(){` +
        `return Object.freeze(Object.assign({},currentInputs));}});`
      : '') +
    `window.conduit=Object.freeze(conduit);` +
    `})();`
  );
}

/// Parse a bridge request from the frame; `null` unless it is well formed:
/// a known method, an id string no longer than 64 characters, and a `params`
/// object whose shape matches the method (a string `key`, an optional string
/// `prefix`, a `value` present for `storage.set`).
export function parsePageBridgeRequest(data: unknown): PageBridgeRequest | null {
  if (data == null || typeof data !== 'object') return null;
  const d = data as Record<string, unknown>;
  if (d.type !== PAGE_BRIDGE_MESSAGE_TYPE) return null;
  if (typeof d.id !== 'string' || d.id.length === 0 || d.id.length > 64) return null;
  if (typeof d.method !== 'string' || !PAGE_BRIDGE_METHODS.has(d.method)) return null;
  const method = d.method as PageBridgeMethod;
  const params = d.params;
  if (params == null || typeof params !== 'object' || Array.isArray(params)) return null;
  const p = params as Record<string, unknown>;
  switch (method) {
    case 'storage.get':
    case 'storage.delete':
      if (typeof p.key !== 'string') return null;
      return { id: d.id, method, params: { key: p.key } };
    case 'storage.set':
      if (typeof p.key !== 'string') return null;
      if (!('value' in p)) return null;
      return { id: d.id, method, params: { key: p.key, value: p.value } };
    case 'storage.keys':
      if (p.prefix !== undefined && typeof p.prefix !== 'string') return null;
      return { id: d.id, method, params: p.prefix === undefined ? {} : { prefix: p.prefix } };
    case 'llm.complete': {
      if (typeof p.prompt !== 'string' || p.prompt.length === 0) return null;
      if (p.system !== undefined && typeof p.system !== 'string') return null;
      if (p.maxTokens !== undefined && typeof p.maxTokens !== 'number') return null;
      if (p.json !== undefined && typeof p.json !== 'boolean') return null;
      if (p.slot !== undefined && p.slot !== 'default' && p.slot !== 'quick') return null;
      const params: PageLlmCompleteParams = { prompt: p.prompt };
      if (p.system !== undefined) params.system = p.system as string;
      if (p.maxTokens !== undefined) params.maxTokens = p.maxTokens as number;
      if (p.json !== undefined) params.json = p.json as boolean;
      if (p.slot !== undefined) params.slot = p.slot as 'default' | 'quick';
      return { id: d.id, method, params };
    }
    case 'os.notify':
      if (typeof p.title !== 'string' || p.title.length === 0) return null;
      if (p.body !== undefined && typeof p.body !== 'string') return null;
      return { id: d.id, method, params: { title: p.title, body: (p.body as string | undefined) ?? '' } };
    case 'os.setAlwaysOnTop':
      if (typeof p.on !== 'boolean') return null;
      return { id: d.id, method, params: { on: p.on } };
    case 'os.registerShortcut':
    case 'os.unregisterShortcut':
      if (typeof p.accelerator !== 'string' || p.accelerator.length === 0 || p.accelerator.length > 64) return null;
      return { id: d.id, method, params: { accelerator: p.accelerator } };
    case 'os.setTray':
      if (p.tooltip !== undefined && typeof p.tooltip !== 'string') return null;
      return { id: d.id, method, params: { tooltip: (p.tooltip as string | undefined) ?? '' } };
    case 'os.removeTray':
      return { id: d.id, method, params: {} };
    default:
      return null;
  }
}
