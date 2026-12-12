/// Canvas for `whiteboard` artifacts. `artifact.contentJson` is a `Board`
/// (types.ts); `boardLayout.ts` positions it, and React Flow draws it: pan,
/// zoom, fit, mini-map.
///
/// With `onArtifactUpdated` the board is editable: drag (into and out of
/// frames), resize, double-click to type, drag from an item's edge to link it,
/// Delete, colours and shapes, add from the toolbar, copy/paste, undo/redo and
/// Tidy up. Each change is a pure board edit (boardEdits.ts), kept for undo
/// and saved shortly after through `save_whiteboard`, which refuses a save
/// based on an old revision (the board changed elsewhere meanwhile). The
/// saved artifact goes back up through `onArtifactUpdated`, so the chat's next
/// turn sees the board as the user left it.
///
/// `readOnly` (a turn is writing this board) stops editing until it ends.
/// The view fits the board when it opens and when someone else changes it,
/// never after the user's own edits.

import '@xyflow/react/dist/style.css';
import './whiteboard.css';
import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactElement } from 'react';
import {
  Background,
  ConnectionMode,
  Controls,
  MiniMap,
  Panel,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type FinalConnectionState,
  type EdgeChangeset,
  type EdgeTypes,
  type NodeChangeset,
  type NodeTypes,
} from '@xyflow/react';
import type { Artifact } from '../../ipc/contracts';
import { saveWhiteboard } from '../../ipc/client';
import { useT } from '../../i18n';
import { itemIdOf, laidOutToFlow, type WbEdge, type WbNode } from './boardToFlow';
import { layoutBoard } from './boardLayout';
import {
  addItem,
  addLink,
  copyItems,
  moveItems,
  pasteClip,
  removeIds,
  resizeItem,
  setColor,
  setLinkLabel,
  setText,
  setType,
  unpinAll,
  type Clip,
} from './boardEdits';
import { parseBoard } from './parseBoard';
import type { Board, ItemColor, ItemType } from './types';
import { CylinderNode } from './nodes/CylinderNode';
import { DiamondNode } from './nodes/DiamondNode';
import { FrameNode, FrameTitleNode } from './nodes/FrameNode';
import { WbEditContext, WbObstacles, type WbEdit } from './nodes/NodeParts';
import type { Rect } from './wireRoute';
import { ShapeNode } from './nodes/ShapeNode';
import { StickyNode } from './nodes/StickyNode';
import { TextNode } from './nodes/TextNode';
import { ARROW_ID, WhiteboardEdge } from './nodes/WhiteboardEdge';
import { WhiteboardToolbar } from './WhiteboardToolbar';
import { clearBoardSelection, selectionOf, setBoardSelection } from './boardSelection';

const NODE_TYPES: NodeTypes = {
  wbShape: ShapeNode,
  wbDiamond: DiamondNode,
  wbCylinder: CylinderNode,
  wbSticky: StickyNode,
  wbText: TextNode,
  wbFrame: FrameNode,
  wbFrameTitle: FrameTitleNode,
};
const EDGE_TYPES: EdgeTypes = { wbEdge: WhiteboardEdge };
/** React Flow 13 reads a bare number as pixels; a percentage is a share of the pane. */
const FIT = { padding: '6%', minZoom: 0.1, maxZoom: 1.25 } as const;
/** Below this, a fitted board's text is too small to read: show its top at a readable size instead. */
const READABLE_ZOOM = 0.55;
/** Room kept clear above the board for the editing toolbar, which floats over the canvas. */
const TOOLBAR_ROOM = 64;
const EDIT_FIT = { ...FIT, padding: { top: `${TOOLBAR_ROOM}px`, x: '6%', bottom: '6%' } } as const;
const PRO_OPTIONS = { hideAttribution: true } as const;
/** A small board fits the panel whole; a map would only cover part of it. */
const MINIMAP_MIN_ITEMS = 30;
/** Quiet time after the last change before it is saved. */
const SAVE_DELAY_MS = 400;
const MAX_UNDO = 100;
const DELETE_KEYS = ['Delete', 'Backspace'];

/** What Copy took, shared by every open board in this window. */
let clipboard: Clip | null = null;

/** Colour of a node in the mini-map, from its item colour class. A frame's
 *  title node is part of the frame there: not drawn. */
const MINIMAP_COLOR = (n: WbNode): string =>
  n.type === 'wbFrameTitle' ? 'transparent' : `var(--wb-${n.data.item.color ?? (n.data.item.type === 'sticky' ? 'yellow' : 'gray')}-line)`;

export interface WhiteboardRendererProps {
  artifact: Artifact;
  /** A turn is changing this board: look, don't touch. */
  readOnly?: boolean;
  /** Makes the board editable; receives the artifact after each save. */
  onArtifactUpdated?: (artifact: Artifact) => void;
}

const isTyping = (el: EventTarget | null) => el instanceof HTMLElement && Boolean(el.closest('input, textarea, [contenteditable="true"]'));

function Canvas({ artifact, readOnly, onArtifactUpdated }: WhiteboardRendererProps): ReactElement {
  const t = useT();
  const stored = useMemo(() => parseBoard(artifact.contentJson), [artifact.contentJson]);
  const editable = Boolean(onArtifactUpdated) && !readOnly && stored !== null;
  const { fitView, getInternalNode, screenToFlowPosition, setViewport, getViewport } = useReactFlow();
  const paneRef = useRef<HTMLDivElement>(null);

  // ---- The board, its history and its saves ----------------------------
  const [board, setBoard] = useState<Board | null>(stored);
  const boardRef = useRef<Board | null>(stored);
  const baseRev = useRef(stored?.rev ?? 0);
  const dirty = useRef(false);
  const past = useRef<Board[]>([]);
  const future = useRef<Board[]>([]);
  const [historyTick, setHistoryTick] = useState(0);
  const [notice, setNotice] = useState<string | null>(null);
  const [fitToken, setFitToken] = useState(0);
  const saveTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const saving = useRef(false);
  const saveAgain = useRef(false);
  const updated = useRef(onArtifactUpdated);
  updated.current = onArtifactUpdated;

  const adopt = useCallback((next: Board | null) => {
    boardRef.current = next;
    baseRev.current = next?.rev ?? 0;
    dirty.current = false;
    past.current = [];
    future.current = [];
    setBoard(next);
    setHistoryTick((n) => n + 1);
    setFitToken((n) => n + 1);
  }, []);

  // The stored board moved on without us (the model wrote it): take it. A
  // change of ours not yet saved is lost, and the user is told.
  useEffect(() => {
    if (!stored) {
      if (boardRef.current) adopt(null);
      return;
    }
    if (stored.rev > baseRev.current || !boardRef.current) {
      if (dirty.current) setNotice(t('artifacts.whiteboard.changedElsewhere'));
      adopt(stored);
    }
  }, [stored, adopt, t]);

  const saveNow = useCallback(async () => {
    if (saveTimer.current) {
      clearTimeout(saveTimer.current);
      saveTimer.current = null;
    }
    const sent = boardRef.current;
    if (!dirty.current || !sent) return;
    if (saving.current) {
      saveAgain.current = true;
      return;
    }
    saving.current = true;
    try {
      const result = await saveWhiteboard(artifact.id, sent, baseRev.current);
      const now = parseBoard(result.artifact.contentJson);
      if (result.status === 'saved') {
        baseRev.current = now?.rev ?? baseRev.current + 1;
        if (boardRef.current === sent) dirty.current = false;
      } else {
        setNotice(t('artifacts.whiteboard.changedElsewhere'));
        adopt(now);
      }
      updated.current?.(result.artifact);
    } catch {
      setNotice(t('artifacts.whiteboard.saveFailed'));
    } finally {
      saving.current = false;
      if (saveAgain.current) {
        saveAgain.current = false;
        void saveNow();
      }
    }
  }, [artifact.id, adopt, t]);

  const scheduleSave = useCallback(() => {
    if (saveTimer.current) clearTimeout(saveTimer.current);
    saveTimer.current = setTimeout(() => void saveNow(), SAVE_DELAY_MS);
  }, [saveNow]);

  // Leaving the board, or a turn starting on it: save what is pending now.
  useEffect(() => () => void saveNow(), [saveNow]);
  useEffect(() => {
    if (readOnly) void saveNow();
  }, [readOnly, saveNow]);

  const commit = useCallback(
    (next: Board) => {
      const prev = boardRef.current;
      if (!prev || next === prev) return;
      past.current = [...past.current, prev].slice(-MAX_UNDO);
      future.current = [];
      boardRef.current = next;
      dirty.current = true;
      setBoard(next);
      setHistoryTick((n) => n + 1);
      setNotice(null);
      scheduleSave();
    },
    [scheduleSave],
  );

  const travel = useCallback(
    (back: boolean) => {
      const from = back ? past : future;
      const to = back ? future : past;
      const prev = boardRef.current;
      const next = from.current[from.current.length - 1];
      if (!prev || !next) return;
      from.current = from.current.slice(0, -1);
      to.current = [...to.current, prev];
      boardRef.current = next;
      dirty.current = true;
      setBoard(next);
      setHistoryTick((n) => n + 1);
      scheduleSave();
    },
    [scheduleSave],
  );

  // ---- Layout and React Flow's view of it ------------------------------
  const laid = useMemo(() => (board ? layoutBoard(board) : null), [board]);
  const flow = useMemo(() => (laid ? laidOutToFlow(laid, editable) : null), [laid, editable]);
  const [nodes, setNodes] = useState<WbNode[]>(flow?.nodes ?? []);
  const [edges, setEdges] = useState<WbEdge[]>(flow?.edges ?? []);
  // Cards wires go around: from the laid-out board, so it changes when an edit
  // lands rather than on every frame of a drag.
  const cards = useMemo(() => {
    const m = new Map<string, Rect>();
    for (const l of laid?.items ?? []) if (l.item.type !== 'frame') m.set(l.id, { x: l.x, y: l.y, w: l.w, h: l.h });
    return m;
  }, [laid]);
  const laidRef = useRef(laid);
  laidRef.current = laid;
  /** Items just added or pasted, to select once their nodes exist. */
  const selectNext = useRef<string[] | null>(null);

  // A new layout replaces the nodes, keeping what was selected.
  useEffect(() => {
    const wanted = selectNext.current;
    selectNext.current = null;
    setNodes((prev) => {
      const sel = new Set(wanted ?? prev.filter((n) => n.selected).map((n) => n.id));
      return (flow?.nodes ?? []).map((n) => (sel.has(n.id) ? { ...n, selected: true } : n));
    });
    setEdges((prev) => {
      const sel = new Set(wanted ?? prev.filter((e) => e.selected).map((e) => e.id));
      return (flow?.edges ?? []).map((e) => (sel.has(e.id) ? { ...e, selected: true } : e));
    });
  }, [flow]);

  const onNodesChange = useCallback((changes: NodeChangeset<WbNode>) => {
    // Removal goes through onDelete, as a board edit.
    for (const c of changes.getByType('remove')) changes.remove(c);
    setNodes((ns) => changes.applyTo(ns));
  }, []);
  const onEdgesChange = useCallback((changes: EdgeChangeset<WbEdge>) => {
    for (const c of changes.getByType('remove')) changes.remove(c);
    setEdges((es) => changes.applyTo(es));
  }, []);

  // Fit when the board opens or is changed by someone else. A tall board
  // that would fit only at an unreadable size shows its top at a readable
  // one instead (scroll to see the rest).
  useEffect(() => {
    if (!laid || !laid.items.length) return undefined;
    const frame = requestAnimationFrame(() => {
      const pane = paneRef.current?.getBoundingClientRect();
      const b = laid.bounds;
      if (pane && pane.width > 0 && b.w > 0 && b.h > 0) {
        const fitAll = Math.min(pane.width / b.w, pane.height / b.h) * 0.94;
        if (fitAll < READABLE_ZOOM) {
          const zoom = Math.min(FIT.maxZoom, Math.max(fitAll, Math.min(READABLE_ZOOM, (pane.width * 0.94) / b.w)));
          if (zoom > fitAll * 1.05) {
            void setViewport({ x: (pane.width - b.w * zoom) / 2 - b.x * zoom, y: (onArtifactUpdated ? TOOLBAR_ROOM : 24) - b.y * zoom, zoom }, { duration: 0 });
            return;
          }
        }
      }
      void fitView({ ...(onArtifactUpdated ? EDIT_FIT : FIT), duration: 0 });
    });
    return () => cancelAnimationFrame(frame);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- refit on an outside change only, not on every edit or fitView identity
  }, [fitToken, artifact.id]);

  // ---- Editing ---------------------------------------------------------
  const [editingId, setEditingId] = useState<string | null>(null);
  useEffect(() => {
    if (!editable) setEditingId(null);
  }, [editable]);

  const selectedIds = useMemo(
    () => [...nodes.filter((n) => n.selected && n.type !== 'wbFrameTitle').map((n) => n.id), ...edges.filter((e) => e.selected).map((e) => e.id)],
    [nodes, edges],
  );
  const selectedItems = useMemo(() => selectedIds.filter((id) => board?.items.some((i) => i.id === id)), [selectedIds, board]);

  // The selection, for the composer's "N items on <board>" chip. Only the
  // board in the panel (the one that can be edited) publishes it.
  const publishes = Boolean(onArtifactUpdated);
  useEffect(() => {
    if (!publishes) return;
    const selection = board ? selectionOf(board, artifact.id, selectedItems) : null;
    // Another open board's selection stays when this one has none.
    if (selection) setBoardSelection(selection);
    else clearBoardSelection(artifact.id);
  }, [publishes, board, artifact.id, selectedItems]);
  useEffect(() => {
    if (!publishes) return;
    return () => clearBoardSelection(artifact.id);
  }, [publishes, artifact.id]);

  const select = useCallback((ids: readonly string[]) => {
    const want = new Set(ids);
    setNodes((ns) => ns.map((n) => (n.selected === want.has(n.id) ? n : { ...n, selected: want.has(n.id) })));
    setEdges((es) => es.map((e) => (e.selected === want.has(e.id) ? e : { ...e, selected: want.has(e.id) })));
  }, []);

  const edit: WbEdit = useMemo(
    () => ({
      editable,
      editingId,
      textLabel: t('artifacts.whiteboard.textLabel'),
      startEdit: (id) => editable && setEditingId(id),
      endEdit: (id, text) => {
        setEditingId(null);
        const b = boardRef.current;
        if (text === null || !b) return;
        commit(b.links.some((l) => l.id === id) ? setLinkLabel(b, id, text) : setText(b, id, text));
        paneRef.current?.focus();
      },
      resized: (id, r) => {
        const b = boardRef.current;
        const l = laidRef.current;
        if (b && l) commit(resizeItem(b, l, id, r));
      },
    }),
    [editable, editingId, commit, t],
  );

  const onNodeDragStop = useCallback(
    (_e: unknown, _node: WbNode, dragged: WbNode[]) => {
      const b = boardRef.current;
      const l = laidRef.current;
      if (!b || !l) return;
      const moves = dragged.flatMap((n) => {
        const abs = getInternalNode(n.id)?.internals.positionAbsolute;
        const was = l.byId[n.id];
        if (!abs || !was || (Math.abs(abs.x - was.x) < 1 && Math.abs(abs.y - was.y) < 1)) return [];
        return [{ id: n.id, x: abs.x, y: abs.y }];
      });
      if (moves.length) commit(moveItems(b, l, moves));
    },
    [commit, getInternalNode],
  );

  // A link runs from where the drag started to wherever it ends on an item:
  // its handle or anywhere on its body. Each side carries a source and a
  // target handle on the same spot, and React Flow reports a drag begun on
  // the target one backwards, so the direction is taken from here instead.
  const onConnectEnd = useCallback(
    (event: MouseEvent | TouchEvent, state: FinalConnectionState) => {
      const b = boardRef.current;
      if (!b || !state.fromNode) return;
      const point = 'changedTouches' in event ? event.changedTouches[0] : event;
      const under = point
        ? document.elementFromPoint(point.clientX, point.clientY)?.closest<HTMLElement>('.react-flow__node')
        : null;
      const to = state.toNode?.id ?? under?.dataset.id;
      if (to) commit(addLink(b, itemIdOf(state.fromNode.id), itemIdOf(to)));
    },
    [commit],
  );

  const removeSelected = useCallback(
    (ids: readonly string[]) => {
      const b = boardRef.current;
      if (b && ids.length) commit(removeIds(b, laidRef.current, ids));
    },
    [commit],
  );

  const onDelete = useCallback(
    ({ nodes: ns, edges: es }: { nodes: WbNode[]; edges: WbEdge[] }) =>
      removeSelected([...ns.filter((n) => n.type !== 'wbFrameTitle').map((n) => n.id), ...es.map((e) => e.id)]),
    [removeSelected],
  );

  /** Board position of the middle of what is on screen, less half a new item. */
  const centre = useCallback(
    (w: number, h: number) => {
      const r = paneRef.current?.getBoundingClientRect();
      if (!r) return { x: 0, y: 0 };
      const p = screenToFlowPosition({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
      return { x: p.x - w / 2, y: p.y - h / 2 };
    },
    [screenToFlowPosition],
  );

  const add = useCallback(
    (type: ItemType) => {
      const b = boardRef.current;
      if (!b) return;
      const text = t(`artifacts.whiteboard.new.${type === 'frame' ? 'frame' : type === 'sticky' ? 'sticky' : type === 'text' ? 'text' : 'box'}`);
      const size = type === 'frame' ? { w: 220, h: 120 } : type === 'sticky' ? { w: 168, h: 90 } : { w: 140, h: 48 };
      const { board: next, id } = addItem(b, laidRef.current, type, text, centre(size.w, size.h), size);
      if (!id) return;
      selectNext.current = [id];
      commit(next);
      setEditingId(id);
    },
    [centre, commit, t],
  );

  const recolor = useCallback(
    (color: ItemColor) => {
      const b = boardRef.current;
      if (b) commit(setColor(b, selectedItems, color));
    },
    [commit, selectedItems],
  );
  const reshape = useCallback(
    (type: ItemType) => {
      const b = boardRef.current;
      if (b) commit(setType(b, selectedItems, type));
    },
    [commit, selectedItems],
  );
  const tidy = useCallback(() => {
    const b = boardRef.current;
    if (!b) return;
    const next = unpinAll(b);
    if (next === b) return;
    commit(next);
    setFitToken((n) => n + 1);
  }, [commit]);

  const copy = useCallback(() => {
    const b = boardRef.current;
    const clip = b ? copyItems(b, laidRef.current, selectedItems) : null;
    if (clip) clipboard = clip;
    return Boolean(clip);
  }, [selectedItems]);
  const paste = useCallback(() => {
    const b = boardRef.current;
    if (!b || !clipboard) return;
    const { board: next, ids } = pasteClip(b, laidRef.current, clipboard);
    if (!ids.length) return;
    selectNext.current = ids;
    commit(next);
    // Paste again and the next copy steps on from this one.
    clipboard = copyItems(next, null, ids);
  }, [commit]);

  const onKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      if (!editable || isTyping(e.target)) return;
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      let handled = true;
      if (mod && key === 'z') travel(!e.shiftKey);
      else if (mod && key === 'y') travel(false);
      else if (mod && key === 'c') handled = copy();
      else if (mod && key === 'x') {
        handled = copy();
        if (handled) removeSelected(selectedIds);
      } else if (mod && key === 'v') paste();
      else if ((e.key === 'Enter' || e.key === 'F2') && selectedItems.length === 1) setEditingId(selectedItems[0]);
      else if (e.key === 'Escape' && selectedIds.length) select([]);
      else handled = false;
      if (handled) {
        e.preventDefault();
        e.stopPropagation();
      }
    },
    [editable, travel, copy, paste, removeSelected, selectedIds, selectedItems, select],
  );

  // historyTick re-renders the undo/redo buttons when the stacks change.
  void historyTick;

  if (!board || (!board.items.length && !editable)) {
    return (
      <div className="wb-empty" role="status">
        {t('artifacts.whiteboard.empty')}
      </div>
    );
  }
  return (
    <WbEditContext.Provider value={edit}>
    <WbObstacles.Provider value={cards}>
      <div
        ref={paneRef}
        className={`wb-pane${editable ? ' wb-editable' : ''}`}
        tabIndex={-1}
        onKeyDown={onKeyDown}
        onBlur={(e) => {
          // Focus leaving the board (to the composer, say): save now, so the
          // next message goes out with the board as the user left it.
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) void saveNow();
        }}
      >
        <svg className="wb-defs" width="0" height="0" aria-hidden="true">
          <defs>
            <marker id={ARROW_ID} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse">
              <path className="wb-arrowhead" d="M0,0 L10,5 L0,10 z" />
            </marker>
          </defs>
        </svg>
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={NODE_TYPES}
          edgeTypes={EDGE_TYPES}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onNodeDragStop={onNodeDragStop}
          onConnectEnd={onConnectEnd}
          onDelete={onDelete}
          onNodeDoubleClick={(_e, n) => editable && setEditingId(n.id)}
          onEdgeDoubleClick={(_e, ed) => editable && setEditingId(ed.id)}
          nodesDraggable={editable}
          nodesConnectable={editable}
          edgesReconnectable={false}
          elementsSelectable
          connectionMode={ConnectionMode.Loose}
          deleteKeyCode={editable ? DELETE_KEYS : null}
          selectionKeyCode={editable ? 'Shift' : null}
          multiSelectionKeyCode={editable ? ['Control', 'Meta', 'Shift'] : null}
          zoomOnDoubleClick={false}
          panOnScroll
          fitView
          fitViewOptions={onArtifactUpdated ? EDIT_FIT : FIT}
          minZoom={FIT.minZoom}
          maxZoom={2}
          proOptions={PRO_OPTIONS}
          aria-label={artifact.title ?? board.title}
        >
          <Background gap={22} size={1} />
          <Controls showInteractive={false} fitViewOptions={onArtifactUpdated ? EDIT_FIT : FIT} />
          {board.items.length >= MINIMAP_MIN_ITEMS ? <MiniMap pannable zoomable nodeColor={MINIMAP_COLOR} nodeStrokeWidth={0} /> : null}
          {editable ? (
            <Panel position="top-left">
              <WhiteboardToolbar
                selection={selectedItems.length}
                anySelected={selectedIds.length > 0}
                canUndo={past.current.length > 0}
                canRedo={future.current.length > 0}
                canTidy={board.items.some((i) => i.pinned || typeof i.x === 'number')}
                onAdd={add}
                onColor={recolor}
                onShape={reshape}
                onDelete={() => removeSelected(selectedIds)}
                onUndo={() => travel(true)}
                onRedo={() => travel(false)}
                onTidy={tidy}
              />
            </Panel>
          ) : null}
          {notice ? (
            <Panel position="bottom-center">
              <div className="wb-notice" role="status">
                <span>{notice}</span>
                <button type="button" className="wb-notice-close" onClick={() => setNotice(null)} aria-label={t('common.actions.dismiss')}>
                  ×
                </button>
              </div>
            </Panel>
          ) : null}
        </ReactFlow>
        {editable && !board.items.length ? <div className="wb-empty-hint">{t('artifacts.whiteboard.emptyEditable')}</div> : null}
      </div>
    </WbObstacles.Provider>
    </WbEditContext.Provider>
  );
}

function WhiteboardRendererImpl(props: WhiteboardRendererProps): ReactElement {
  return (
    <div className="wb-canvas">
      <ReactFlowProvider>
        <Canvas key={props.artifact.id} {...props} />
      </ReactFlowProvider>
    </div>
  );
}

export const WhiteboardRenderer = memo(WhiteboardRendererImpl);
