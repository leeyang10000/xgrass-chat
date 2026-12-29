import {
  ArrowUpRight,
  Check,
  Circle,
  Download,
  LayoutGrid,
  Pencil,
  Square,
  Type,
  Undo2,
  X,
} from 'lucide-react'
import type { LucideIcon } from 'lucide-react'
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useLocale } from "../lib/locale"
import {
  cancelScreenshot,
  finishScreenshot,
  saveScreenshot,
  screenshotBitmap,
  screenshotFrame,
  type ScreenshotFrame,
} from "../lib/screenshot"
import {
  boundsAt,
  clamp,
  encodeCropRequest,
  hitHandle,
  MIN_SELECTION,
  MOSAIC_BLOCK,
  moveRect,
  mosaicGrid,
  pixelCrop,
  pointInRect,
  rectBetween,
  resizeRect,
  selectionFromDrag,
  topmostRectAt,
  type Bounds,
  type Handle,
  type Point,
  type Rect,
} from "../lib/screenshot-tools"

type Tool = 'none' | 'rect' | 'ellipse' | 'arrow' | 'pen' | 'mosaic' | 'text'
type DrawTool = Exclude<Tool, 'none'>

interface Annotation {
  tool: DrawTool
  color: string
  /** Stroke width in CSS pixels; for mosaic this is the block size. */
  width: number
  start: Point
  end: Point
  points?: Point[]
  text?: string
  fontSize?: number
  /** Live previews are clipped to the selection. */
  clip?: Rect
}

/** Pointer travel below this is a click, not a drag, in CSS pixels. */
const CLICK_SLOP = 4

/** WeChat's ink colours. */
const COLORS = ['#e11d48', '#f59e0b', '#16a34a', '#2563eb', '#f8fafc', '#0f172a']
const WIDTHS = [2, 4, 8]
const TEXT_SIZES = [14, 18, 26]

const TOOLS: { id: DrawTool; icon: LucideIcon; label: string }[] = [
  { id: 'rect', icon: Square, label: 'rect' },
  { id: 'ellipse', icon: Circle, label: 'ellipse' },
  { id: 'arrow', icon: ArrowUpRight, label: 'arrow' },
  { id: 'pen', icon: Pencil, label: 'pen' },
  { id: 'mosaic', icon: LayoutGrid, label: 'mosaic' },
  { id: 'text', icon: Type, label: 'text' },
]

const HANDLE_CURSORS: Record<Handle, string> = {
  nw: 'nwse-resize',
  n: 'ns-resize',
  ne: 'nesw-resize',
  e: 'ew-resize',
  se: 'nwse-resize',
  s: 'ns-resize',
  sw: 'nesw-resize',
  w: 'ew-resize',
}

const HANDLE_POINTS: Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']

function dimOutside(
  ctx: CanvasRenderingContext2D,
  viewWidth: number,
  viewHeight: number,
  rect: Rect,
) {
  const right = rect.x + rect.width
  const bottom = rect.y + rect.height
  ctx.fillStyle = 'rgba(0, 0, 0, 0.45)'
  ctx.fillRect(0, 0, viewWidth, Math.max(0, rect.y))
  ctx.fillRect(0, bottom, viewWidth, Math.max(0, viewHeight - bottom))
  ctx.fillRect(0, rect.y, Math.max(0, rect.x), rect.height)
  ctx.fillRect(right, rect.y, Math.max(0, viewWidth - right), rect.height)
}

/** Hover preview (blue) or a full dim when nothing is under the cursor. */
function paintHoverOrDim(
  ctx: CanvasRenderingContext2D,
  viewWidth: number,
  viewHeight: number,
  hover: Rect | null,
) {
  if (!hover) {
    ctx.fillStyle = 'rgba(0, 0, 0, 0.45)'
    ctx.fillRect(0, 0, viewWidth, viewHeight)
    return
  }
  dimOutside(ctx, viewWidth, viewHeight, hover)
  ctx.strokeStyle = 'rgba(64, 158, 255, 0.95)'
  ctx.lineWidth = 1
  ctx.strokeRect(
    hover.x + 0.5,
    hover.y + 0.5,
    Math.max(0, hover.width - 1),
    Math.max(0, hover.height - 1),
  )
}

type Drag =
  | { kind: 'select'; anchor: Point; bounds: Bounds; moved: boolean }
  | { kind: 'move'; origin: Point; base: Rect; bounds: Bounds }
  | { kind: 'resize'; origin: Point; base: Rect; handle: Handle; bounds: Bounds }
  | { kind: 'draw'; origin: Point }
  | { kind: 'text' }

let mosaicScratch: HTMLCanvasElement | null = null

function handlePoint(rect: Rect, handle: Handle): Point {
  const x = handle.includes('w')
    ? rect.x
    : handle.includes('e')
      ? rect.x + rect.width
      : rect.x + rect.width / 2
  const y = handle.includes('n')
    ? rect.y
    : handle.includes('s')
      ? rect.y + rect.height
      : rect.y + rect.height / 2
  return { x, y }
}

function annotationBounds(annotation: Annotation): Rect {
  return rectBetween(annotation.start, annotation.end)
}

function isMeaningful(annotation: Annotation): boolean {
  if (annotation.tool === 'pen') return (annotation.points?.length ?? 0) > 1
  const rect = annotationBounds(annotation)
  return rect.width >= 3 || rect.height >= 3
}

function strokeStyle(ctx: CanvasRenderingContext2D, annotation: Annotation) {
  ctx.strokeStyle = annotation.color
  ctx.fillStyle = annotation.color
  ctx.lineWidth = annotation.width
  ctx.lineCap = 'round'
  ctx.lineJoin = 'round'
}

function drawArrow(ctx: CanvasRenderingContext2D, annotation: Annotation) {
  const { start, end } = annotation
  const angle = Math.atan2(end.y - start.y, end.x - start.x)
  const length = Math.hypot(end.x - start.x, end.y - start.y)
  if (length < 1) return
  const head = Math.min(length, Math.max(10, annotation.width * 4))
  const spread = 0.48

  ctx.beginPath()
  ctx.moveTo(start.x, start.y)
  ctx.lineTo(end.x, end.y)
  ctx.stroke()

  ctx.beginPath()
  ctx.moveTo(end.x, end.y)
  ctx.lineTo(
    end.x - head * Math.cos(angle - spread),
    end.y - head * Math.sin(angle - spread),
  )
  ctx.moveTo(end.x, end.y)
  ctx.lineTo(
    end.x - head * Math.cos(angle + spread),
    end.y - head * Math.sin(angle + spread),
  )
  ctx.stroke()
}

function drawPen(ctx: CanvasRenderingContext2D, annotation: Annotation) {
  const points = annotation.points ?? [annotation.start, annotation.end]
  if (points.length === 0) return
  ctx.beginPath()
  if (points.length === 1) {
    ctx.arc(points[0].x, points[0].y, annotation.width / 2, 0, Math.PI * 2)
    ctx.fill()
    return
  }
  ctx.moveTo(points[0].x, points[0].y)
  for (let index = 1; index < points.length - 1; index += 1) {
    const current = points[index]
    const next = points[index + 1]
    ctx.quadraticCurveTo(
      current.x,
      current.y,
      (current.x + next.x) / 2,
      (current.y + next.y) / 2,
    )
  }
  const last = points[points.length - 1]
  ctx.lineTo(last.x, last.y)
  ctx.stroke()
}

function drawMosaic(
  ctx: CanvasRenderingContext2D,
  annotation: Annotation,
  frame: ScreenshotFrame,
  source: CanvasImageSource,
) {
  const rect = mosaicGrid(
    annotationBounds(annotation),
    Math.max(MOSAIC_BLOCK, annotation.width),
  )
  const viewWidth = window.innerWidth
  const viewHeight = window.innerHeight
  const scaleX = frame.width / viewWidth
  const scaleY = frame.height / viewHeight
  const block = Math.max(MOSAIC_BLOCK, annotation.width)

  const sourceX = clamp(rect.x * scaleX, 0, frame.width)
  const sourceY = clamp(rect.y * scaleY, 0, frame.height)
  const sourceRight = clamp((rect.x + rect.width) * scaleX, 0, frame.width)
  const sourceBottom = clamp((rect.y + rect.height) * scaleY, 0, frame.height)
  if (sourceRight - sourceX < 1 || sourceBottom - sourceY < 1) return

  const scratch = mosaicScratch ?? document.createElement('canvas')
  mosaicScratch = scratch
  scratch.width = Math.max(1, Math.round(rect.width / block))
  scratch.height = Math.max(1, Math.round(rect.height / block))
  const scratchCtx = scratch.getContext('2d')
  if (!scratchCtx) return
  scratchCtx.imageSmoothingEnabled = true
  scratchCtx.drawImage(
    source,
    sourceX,
    sourceY,
    sourceRight - sourceX,
    sourceBottom - sourceY,
    0,
    0,
    scratch.width,
    scratch.height,
  )

  ctx.save()
  ctx.imageSmoothingEnabled = false
  ctx.drawImage(
    scratch,
    0,
    0,
    scratch.width,
    scratch.height,
    rect.x,
    rect.y,
    rect.width,
    rect.height,
  )
  ctx.restore()
}

function drawAnnotation(
  ctx: CanvasRenderingContext2D,
  annotation: Annotation,
  frame: ScreenshotFrame,
  source: CanvasImageSource | null,
) {
  const clip = annotation.clip
  ctx.save()
  if (clip) {
    ctx.beginPath()
    ctx.rect(clip.x, clip.y, clip.width, clip.height)
    ctx.clip()
  }
  strokeStyle(ctx, annotation)

  switch (annotation.tool) {
    case 'rect': {
      const rect = annotationBounds(annotation)
      ctx.strokeRect(rect.x, rect.y, rect.width, rect.height)
      break
    }
    case 'ellipse': {
      const rect = annotationBounds(annotation)
      ctx.beginPath()
      ctx.ellipse(
        rect.x + rect.width / 2,
        rect.y + rect.height / 2,
        Math.max(0.5, rect.width / 2),
        Math.max(0.5, rect.height / 2),
        0,
        0,
        Math.PI * 2,
      )
      ctx.stroke()
      break
    }
    case 'arrow':
      drawArrow(ctx, annotation)
      break
    case 'pen':
      drawPen(ctx, annotation)
      break
    case 'mosaic':
      if (source) drawMosaic(ctx, annotation, frame, source)
      break
    case 'text': {
      if (!annotation.text) break
      ctx.font = `${annotation.fontSize ?? 18}px "Microsoft YaHei", "PingFang SC", system-ui, sans-serif`
      ctx.textBaseline = 'top'
      ctx.fillText(annotation.text, annotation.start.x, annotation.start.y)
      break
    }
  }
  ctx.restore()
}

/**
 * The annotation layer at the frozen frame's physical size, so its pixels line
 * up one-to-one with the BMP crop Rust takes. If the canvas has not been sized
 * to the frame yet, scale it into a scratch canvas instead of reading the wrong
 * rectangle out of the layer.
 */
function annotationContext(
  canvas: HTMLCanvasElement,
  frame: ScreenshotFrame,
): CanvasRenderingContext2D | null {
  if (canvas.width === frame.width && canvas.height === frame.height) {
    return canvas.getContext('2d', { willReadFrequently: true })
  }
  const scaled = document.createElement('canvas')
  scaled.width = frame.width
  scaled.height = frame.height
  const ctx = scaled.getContext('2d', { willReadFrequently: true })
  if (!ctx) return null
  ctx.drawImage(canvas, 0, 0, frame.width, frame.height)
  return ctx
}

export function ScreenshotOverlay() {
  const { t } = useLocale()
  const baseRef = useRef<HTMLCanvasElement>(null)
  const annotateRef = useRef<HTMLCanvasElement>(null)
  const uiRef = useRef<HTMLCanvasElement>(null)
  const toolbarRef = useRef<HTMLDivElement>(null)

  const [frame, setFrame] = useState<ScreenshotFrame | null>(null)
  const [bitmap, setBitmap] = useState<ImageBitmap | null>(null)
  const [selection, setSelection] = useState<Rect | null>(null)
  const [dragRect, setDragRect] = useState<Rect | null>(null)
  const [tool, setTool] = useState<Tool>('none')
  const [color, setColor] = useState(COLORS[0])
  const [thickness, setThickness] = useState(1)
  const [annotations, setAnnotations] = useState<Annotation[]>([])
  const [draft, setDraft] = useState<Annotation | null>(null)
  const [hover, setHover] = useState<Point | null>(null)
  const [textInput, setTextInput] = useState<{ point: Point; value: string } | null>(
    null,
  )
  const [error, setError] = useState<string | null>(null)
  const [toolbarPos, setToolbarPos] = useState<Point>({ x: 0, y: 0 })
  const [placed, setPlaced] = useState(false)
  // Re-render when the window is refitted for a new monitor DPI so the size
  // badge and monitor bounds use the fresh viewport.
  const [sizeTick, setSizeTick] = useState(0)

  const drag = useRef<Drag | null>(null)
  const draftRef = useRef<Annotation | null>(null)
  const textRef = useRef<{ point: Point; value: string } | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  // WebView2 fires the click's focus/blur after pointerup; until the text input
  // has really received focus, a blur must not commit it.
  const textFocusReady = useRef(false)
  const busy = useRef(false)
  // The frozen frame metadata is fetched on every capture; its 4K pixels only
  // when a mosaic stroke needs to sample them.
  const frameRef = useRef<ScreenshotFrame | null>(null)
  const bitmapRef = useRef<ImageBitmap | null>(null)
  const bitmapLoad = useRef<Promise<ImageBitmap | null> | null>(null)
  const bitmapRequest = useRef(0)
  /** Bumped per capture so an in-flight decode cannot land on a newer frame. */
  const generation = useRef(0)

  // Tells the Rust-side Escape fallback that this page owns the keyboard.
  useEffect(() => {
    ;(window as unknown as Record<string, boolean>).__XGRASS_SCREENSHOT_READY = true
  }, [])

  useLayoutEffect(() => {
    const canvas = baseRef.current
    if (!canvas || !bitmap || !frame || frame.native) return
    canvas.width = frame.width
    canvas.height = frame.height
    canvas.getContext('2d')?.drawImage(bitmap, 0, 0)
  }, [bitmap, frame])

  const drawAnnotations = useCallback(() => {
    const canvas = annotateRef.current
    const current = frame
    if (!canvas || !current) return
    // Confirm can follow a mosaic decode before React commits the bitmap.
    const source = bitmap ?? bitmapRef.current
    if (canvas.width !== current.width || canvas.height !== current.height) {
      canvas.width = current.width
      canvas.height = current.height
    }
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const scaleX = canvas.width / window.innerWidth
    const scaleY = canvas.height / window.innerHeight
    ctx.setTransform(scaleX, 0, 0, scaleY, 0, 0)
    ctx.clearRect(0, 0, window.innerWidth, window.innerHeight)
    ctx.imageSmoothingEnabled = true

    const clip = selection ?? undefined
    for (const annotation of annotations) {
      drawAnnotation(ctx, clip ? { ...annotation, clip } : annotation, current, source)
    }
    if (draft) drawAnnotation(ctx, clip ? { ...draft, clip } : draft, current, source)
  }, [annotations, bitmap, draft, frame, selection, sizeTick])

  const scaleX = frame ? frame.width / window.innerWidth : 1
  const scaleY = frame ? frame.height / window.innerHeight : 1

  // Stable rect identities keep the mask intact while moving within a window.
  const windows = useMemo(() => (frame?.windows ?? []).map((rect) => ({
    x: rect.x / scaleX,
    y: rect.y / scaleY,
    width: rect.width / scaleX,
    height: rect.height / scaleY,
    z: rect.z,
  })), [frame, scaleX, scaleY])
  const windowAt = useCallback((point: Point) => topmostRectAt(windows, point), [windows])

  // WeChat highlights a window while hovering; the preview disappears as soon
  // as a real drag or selection exists.
  const hoverWindow = useMemo(
    () => (!selection && !dragRect && hover && frame ? windowAt(hover) : null),
    [dragRect, frame, hover, selection, windowAt],
  )

  useLayoutEffect(() => {
    const canvas = uiRef.current
    if (!canvas || !frame) return
    const viewWidth = window.innerWidth
    const viewHeight = window.innerHeight
    const dpr = window.devicePixelRatio || 1
    const backingWidth = Math.max(1, Math.round(viewWidth * dpr))
    const backingHeight = Math.max(1, Math.round(viewHeight * dpr))
    if (canvas.width !== backingWidth || canvas.height !== backingHeight) {
      canvas.width = backingWidth
      canvas.height = backingHeight
    }
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
    ctx.clearRect(0, 0, viewWidth, viewHeight)

    const rect = dragRect ?? selection
    if (!rect) {
      paintHoverOrDim(ctx, viewWidth, viewHeight, hoverWindow)
      return
    }

    // Dim everything except the selection; the frozen frame stays readable.
    dimOutside(ctx, viewWidth, viewHeight, rect)

    if (!selection) return

    ctx.strokeStyle = 'rgba(255, 255, 255, 0.92)'
    ctx.lineWidth = 1
    ctx.strokeRect(
      selection.x + 0.5,
      selection.y + 0.5,
      Math.max(0, selection.width - 1),
      Math.max(0, selection.height - 1),
    )

    for (const handle of HANDLE_POINTS) {
      const point = handlePoint(selection, handle)
      ctx.beginPath()
      ctx.fillStyle = '#ffffff'
      ctx.fillRect(point.x - 3, point.y - 3, 6, 6)
      ctx.strokeStyle = 'rgba(0, 0, 0, 0.35)'
      ctx.strokeRect(point.x - 3.5, point.y - 3.5, 7, 7)
    }
  }, [dragRect, frame, hoverWindow, selection, sizeTick])

  useEffect(() => {
    const onResize = () => setSizeTick((tick) => tick + 1)
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])

  useLayoutEffect(drawAnnotations, [drawAnnotations])

  /** Only mosaic strokes and the non-native fallback need a full decode. */
  const ensureBitmap = useCallback(async (): Promise<boolean> => {
    if (bitmapRef.current) return true
    const info = frameRef.current
    if (!info) return false
    if (!bitmapLoad.current) {
      const requested = generation.current
      const requestId = bitmapRequest.current + 1
      bitmapRequest.current = requestId
      bitmapLoad.current = (async () => {
        const started = performance.now()
        try {
          const decoded = await screenshotBitmap(info.url)
          if (requested !== generation.current) {
            decoded.close()
            return null
          }
          bitmapRef.current = decoded
          setBitmap(decoded)
          console.info(`[screenshot] fetch+bitmap ${Math.round(performance.now() - started)}ms`)
          return decoded
        } catch (cause) {
          if (requested === generation.current) setError(String(cause))
          return null
        } finally {
          if (bitmapRequest.current === requestId) bitmapLoad.current = null
        }
      })()
    }
    return (await bitmapLoad.current) != null
  }, [])

  const reset = useCallback(() => {
    generation.current += 1
    frameRef.current = null
    drag.current = null
    bitmapRef.current?.close()
    bitmapRef.current = null
    bitmapLoad.current = null
    setFrame(null)
    setHover(null)
    setBitmap(null)
    setSelection(null)
    setDragRect(null)
    setAnnotations([])
    setDraft(null)
    draftRef.current = null
    setTextInput(null)
    textRef.current = null
    setTool('none')
    setColor(COLORS[0])
    setThickness(1)
    setError(null)
    setPlaced(false)
  }, [])

  const load = useCallback((info: ScreenshotFrame) => {
    if (frameRef.current?.url === info.url) return
    reset()
    frameRef.current = info
    setFrame(info)
    setHover({
      x: info.cursorX * window.innerWidth / info.width,
      y: info.cursorY * window.innerHeight / info.height,
    })
    if (!info.native) void ensureBitmap()
  }, [ensureBitmap, reset])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    void import('@tauri-apps/api/event')
      .then(({ listen }) =>
        Promise.all([
          listen<ScreenshotFrame>('screenshot-ready', ({ payload }) => load(payload)),
          listen('screenshot-closed', reset),
          listen<string>('screenshot-save-error', (event) => {
            setError(event.payload)
          }),
        ]),
      )
      .then((stops) => {
        if (disposed) {
          stops.forEach((stop) => stop())
          return
        }
        unlisten = () => stops.forEach((stop) => stop())
        // A hotkey can arrive before this webview subscribed to the event.
        const requested = generation.current
        void screenshotFrame().then((info) => {
          if (info && !disposed && requested === generation.current) load(info)
        })
      })
      .catch(() => {})
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [load, reset])

  useEffect(() => {
    if (!error) return
    const timer = window.setTimeout(() => setError(null), 4000)
    return () => window.clearTimeout(timer)
  }, [error])

  // The mosaic is the only tool that samples the frozen pixels, so picking it
  // is what pulls the 4K decode; every other tool works on the mask alone.
  useEffect(() => {
    if (tool === 'mosaic') void ensureBitmap()
  }, [ensureBitmap, tool])

  const textOpen = textInput !== null

  useEffect(() => {
    if (!textOpen) {
      textFocusReady.current = false
      return
    }
    // Focus after the browser has finished the click that opened the editor.
    // Blur is ignored until then, otherwise that click's own focus change
    // would commit an empty text and close the input immediately.
    textFocusReady.current = false
    let second = 0
    const first = requestAnimationFrame(() => {
      inputRef.current?.focus()
      second = requestAnimationFrame(() => {
        textFocusReady.current = true
      })
    })
    return () => {
      cancelAnimationFrame(first)
      cancelAnimationFrame(second)
    }
  }, [textOpen])

  const monitorBounds = useCallback((): Bounds[] => {
    if (!frame) return [{ x: 0, y: 0, width: window.innerWidth, height: window.innerHeight }]
    return frame.monitors.map((monitor) => ({
      x: monitor.x / scaleX,
      y: monitor.y / scaleY,
      width: monitor.width / scaleX,
      height: monitor.height / scaleY,
    }))
  }, [frame, scaleX, scaleY])

  const boundsFor = useCallback(
    (point: Point): Bounds => {
      const bounds = boundsAt(monitorBounds(), point)
      return bounds ?? { x: 0, y: 0, width: window.innerWidth, height: window.innerHeight }
    },
    [monitorBounds],
  )

  const setDraftBoth = useCallback((next: Annotation | null) => {
    draftRef.current = next
    setDraft(next)
  }, [])

  const openText = (point: Point) => {
    textFocusReady.current = false
    const next = { point, value: '' }
    textRef.current = next
    setTextInput(next)
  }

  const updateText = (value: string) => {
    if (!textRef.current) return
    const next = { ...textRef.current, value }
    textRef.current = next
    setTextInput(next)
  }

  const commitText = useCallback(() => {
    const current = textRef.current
    if (!current) return
    textRef.current = null
    setTextInput(null)
    const text = current.value.trim()
    if (!text) return
    const annotation: Annotation = {
      tool: 'text',
      color,
      width: WIDTHS[thickness],
      start: current.point,
      end: current.point,
      text,
      fontSize: TEXT_SIZES[thickness],
    }
    setAnnotations((previous) => [...previous, annotation])
  }, [color, thickness])

  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!frame) return
    if (event.button !== 0) return

    if (textRef.current) {
      commitText()
      return
    }

    const point: Point = { x: event.clientX, y: event.clientY }

    if (selection) {
      const handle = hitHandle(point, selection)
      if (handle) {
        event.currentTarget.setPointerCapture(event.pointerId)
        drag.current = {
          kind: 'resize',
          origin: point,
          base: selection,
          handle,
          bounds: boundsFor(point),
        }
        return
      }

      if (pointInRect(point, selection)) {
        if (tool === 'none') {
          event.currentTarget.setPointerCapture(event.pointerId)
          drag.current = {
            kind: 'move',
            origin: point,
            base: selection,
            bounds: boundsFor(point),
          }
          return
        }
        if (tool === 'text') {
          // Jam's QTextEdit is focused on release. Capturing the pointer here
          // made WebView2 blur the input on the following pointerup.
          drag.current = { kind: 'text' }
          return
        }
        // Mosaic samples the frozen pixels, so the lazy decode has to be on its
        // way before the first stroke.
        if (tool === 'mosaic') void ensureBitmap()
        event.currentTarget.setPointerCapture(event.pointerId)
        drag.current = { kind: 'draw', origin: point }
        setDraftBoth({
          tool,
          color,
          width: tool === 'mosaic' ? MOSAIC_BLOCK + thickness * 4 : WIDTHS[thickness],
          start: point,
          end: point,
          points: tool === 'pen' ? [point] : undefined,
        })
        return
      }
    }

    // Outside any selection: start a fresh manual drag. A click that stays
    // inside the slop adopts the highlighted window instead.
    event.currentTarget.setPointerCapture(event.pointerId)
    drag.current = { kind: 'select', anchor: point, bounds: boundsFor(point), moved: false }
    setDragRect(null)
    setSelection(null)
    setAnnotations([])
    setDraftBoth(null)
    setPlaced(false)
  }

  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    const point: Point = { x: event.clientX, y: event.clientY }
    setHover(point)
    const state = drag.current
    if (!state) return

    if (state.kind === 'select') {
      if (!state.moved) {
        if (Math.hypot(point.x - state.anchor.x, point.y - state.anchor.y) < CLICK_SLOP) {
          return
        }
        // Once the pointer really moves this round is a manual selection and
        // must never snap to a window rectangle.
        state.moved = true
      }
      setDragRect(selectionFromDrag(state.anchor, point, state.bounds))
      return
    }
    if (state.kind === 'text') return
    if (state.kind === 'move') {
      setSelection(
        moveRect(
          state.base,
          point.x - state.origin.x,
          point.y - state.origin.y,
          state.bounds,
        ),
      )
      return
    }
    if (state.kind === 'resize') {
      setSelection(
        resizeRect(
          state.base,
          state.handle,
          point.x - state.origin.x,
          point.y - state.origin.y,
          state.bounds,
        ),
      )
      return
    }
    const current = draftRef.current
    if (!current) return
    setDraftBoth(
      current.tool === 'pen' && current.points
        ? { ...current, end: point, points: [...current.points, point] }
        : { ...current, end: point },
    )
  }

  const onPointerUp = (event: React.PointerEvent<HTMLDivElement>) => {
    const state = drag.current
    drag.current = null
    if (!state) return

    if (state.kind === 'text') {
      openText({ x: event.clientX, y: event.clientY })
      return
    }

    if (state.kind === 'select') {
      const point = { x: event.clientX, y: event.clientY }
      // A click (no drag) takes the highlighted window rectangle. This is the
      // WeChat "click a window to capture it" path.
      if (!state.moved) {
        setDragRect(null)
        const target = windowAt(point) ?? hoverWindow
        if (target) {
          setSelection(target)
          setPlaced(false)
        }
        return
      }
      const rect = selectionFromDrag(state.anchor, point, state.bounds)
      setDragRect(null)
      if (rect.width >= MIN_SELECTION && rect.height >= MIN_SELECTION) {
        setSelection(rect)
        setPlaced(false)
      }
      return
    }

    if (state.kind === 'draw') {
      const annotation = draftRef.current
      setDraftBoth(null)
      if (annotation && isMeaningful(annotation)) {
        setAnnotations((previous) => [...previous, annotation])
      }
    }
  }

  const undo = useCallback(() => {
    setAnnotations((previous) => previous.slice(0, -1))
  }, [])

  /**
   * Build the confirm / save request: the selection in the frozen frame's
   * physical pixels plus the annotation layer's raw RGBA. The frozen frame
   * stays native unless a mosaic needs to sample it.
   */
  const compose = useCallback(async (): Promise<Uint8Array | null> => {
    const annotate = annotateRef.current
    const info = frameRef.current
    if (!selection || !annotate || !info) return null
    const crop = pixelCrop(
      selection,
      info.width / window.innerWidth,
      info.height / window.innerHeight,
      info.width,
      info.height,
    )
    if (annotations.length === 0) return encodeCropRequest(crop, null)

    // A mosaic samples the frozen pixels, so the decode must be finished and
    // the annotations repainted before their pixels are read. Waiting for the
    // effect that follows `ensureBitmap` would race the confirm click.
    if (annotations.some((annotation) => annotation.tool === 'mosaic')) {
      if (!(await ensureBitmap())) return null
      drawAnnotations()
    }
    const ctx = annotationContext(annotate, info)
    if (!ctx) return null
    const layer = ctx.getImageData(crop.x, crop.y, crop.width, crop.height)
    return encodeCropRequest(crop, new Uint8Array(layer.data.buffer))
  }, [annotations, drawAnnotations, ensureBitmap, selection])

  const finish = useCallback(async () => {
    if (busy.current || !selection) return
    busy.current = true
    try {
      const request = await compose()
      if (request) await finishScreenshot(request)
    } catch (cause) {
      setError(String(cause))
    } finally {
      busy.current = false
    }
  }, [compose, selection])

  const save = useCallback(async () => {
    if (busy.current || !selection) return
    busy.current = true
    try {
      const request = await compose()
      if (request) await saveScreenshot(request)
    } catch (cause) {
      setError(String(cause))
    } finally {
      busy.current = false
    }
  }, [compose, selection])

  const cancel = useCallback(() => {
    void cancelScreenshot()
  }, [])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
        return
      }
      if (event.key === 'Escape') {
        event.preventDefault()
        cancel()
        return
      }
      if (event.key === 'Enter') {
        event.preventDefault()
        void finish()
        return
      }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z') {
        event.preventDefault()
        undo()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [cancel, finish, undo])

  useLayoutEffect(() => {
    if (!selection) {
      setPlaced(false)
      return
    }
    const element = toolbarRef.current
    if (!element) return
    const { width, height } = element.getBoundingClientRect()
    const viewWidth = window.innerWidth
    const viewHeight = window.innerHeight
    const margin = 10
    let left = selection.x + selection.width - width
    let top = selection.y + selection.height + margin
    if (top + height > viewHeight - margin) top = selection.y - height - margin
    if (top < margin) top = selection.y + selection.height + margin
    left = clamp(left, margin, viewWidth - width - margin)
    top = clamp(top, margin, viewHeight - height - margin)
    setToolbarPos((previous) =>
      previous.x === left && previous.y === top ? previous : { x: left, y: top },
    )
    setPlaced(true)
  }, [selection, sizeTick, tool])

  if (!frame) return null

  const handleText = textInput
  const drawing = tool !== 'none'
  const showsColors = drawing && tool !== 'mosaic'
  const cursor = (() => {
    if (selection && hover) {
      const handle = hitHandle(hover, selection)
      if (handle) return HANDLE_CURSORS[handle]
      if (pointInRect(hover, selection)) {
        if (tool === 'none') return 'move'
        if (tool === 'text') return 'text'
      }
    }
    return 'crosshair'
  })()

  return (
    <div
      className="ss-root"
      style={{ cursor }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={() => {
        drag.current = null
        setDragRect(null)
        setDraftBoth(null)
      }}
      onPointerLeave={() => setHover(null)}
      onContextMenu={(event) => {
        event.preventDefault()
        cancel()
      }}
    >
      {!frame.native && <canvas ref={baseRef} className="ss-layer" />}
      <canvas ref={annotateRef} className="ss-layer" />
      <canvas ref={uiRef} className="ss-layer ss-ui" />

      {!selection && hover && (
        <>
          <div className="ss-crosshair ss-crosshair-v" style={{ left: hover.x }} />
          <div className="ss-crosshair ss-crosshair-h" style={{ top: hover.y }} />
        </>
      )}

      {!selection && (
        <div className="ss-hint">{t('screenshot.hint')}</div>
      )}

      {selection && (
        <div
          className="ss-size"
          style={{
            left: selection.x,
            top: selection.y < 24 ? selection.y + 8 : selection.y,
            transform: selection.y < 24 ? 'none' : undefined,
          }}
        >
          {Math.round(selection.width * scaleX)} × {Math.round(selection.height * scaleY)}
        </div>
      )}

      {selection && (
        <div
          ref={toolbarRef}
          className="ss-toolbar"
          style={{
            left: toolbarPos.x,
            top: toolbarPos.y,
            visibility: placed ? 'visible' : 'hidden',
          }}
          onPointerDown={(event) => {
            event.stopPropagation()
            // WebKit does not always blur the input when clicking a button.
            if (event.button === 0) commitText()
          }}
          onContextMenu={(event) => event.preventDefault()}
        >
          <div className="ss-row">
            {TOOLS.map(({ id, icon: Icon, label }) => (
              <button
                key={id}
                type="button"
                className="ss-btn"
                aria-pressed={tool === id}
                title={t(`screenshot.tools.${label}`)}
                onClick={() => setTool(tool === id ? 'none' : id)}
              >
                <Icon />
              </button>
            ))}
            <span className="ss-divider" />
            <button
              type="button"
              className="ss-btn"
              title={t('screenshot.undo')}
              disabled={annotations.length === 0}
              onClick={undo}
            >
              <Undo2 />
            </button>
            <button
              type="button"
              className="ss-btn"
              title={t('screenshot.save')}
              onClick={() => void save()}
            >
              <Download />
            </button>
            <button
              type="button"
              className="ss-btn ss-close"
              title={t('screenshot.cancel')}
              onClick={cancel}
            >
              <X />
            </button>
            <button
              type="button"
              className="ss-btn ss-done"
              title={t('screenshot.copy')}
              onClick={() => void finish()}
            >
              <Check />
            </button>
          </div>

          {drawing && (
            <div className="ss-row ss-options">
              {showsColors && (
                <div className="ss-swatches" role="radiogroup" aria-label={t('screenshot.color')}>
                  {COLORS.map((value) => (
                    <button
                      key={value}
                      type="button"
                      role="radio"
                      aria-checked={color === value}
                      aria-label={value}
                      className="ss-swatch"
                      style={{ background: value }}
                      onClick={() => setColor(value)}
                    />
                  ))}
                </div>
              )}
              <div className="ss-widths" role="radiogroup" aria-label={t('screenshot.width')}>
                {WIDTHS.map((width, index) => (
                  <button
                    key={width}
                    type="button"
                    role="radio"
                    aria-checked={thickness === index}
                    aria-label={`${width}px`}
                    className="ss-width"
                    onClick={() => setThickness(index)}
                  >
                    <span style={{ width: 4 + index * 3, height: 4 + index * 3 }} />
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {handleText && (
        <input
          ref={inputRef}
          className="ss-text"
          style={{
            left: handleText.point.x,
            top: handleText.point.y,
            color,
            fontSize: TEXT_SIZES[thickness],
          }}
          value={handleText.value}
          spellCheck={false}
          placeholder={t('screenshot.textPlaceholder')}
          onChange={(event) => updateText(event.target.value)}
          onPointerDown={(event) => event.stopPropagation()}
          onKeyDown={(event) => {
            event.stopPropagation()
            if (event.nativeEvent.isComposing || event.keyCode === 229) return
            if (event.key === 'Enter') {
              event.preventDefault()
              commitText()
            }
            if (event.key === 'Escape') {
              event.preventDefault()
              textRef.current = null
              setTextInput(null)
            }
          }}
          onBlur={() => {
            if (textFocusReady.current) commitText()
          }}
        />
      )}

      {error && <div className="ss-error">{error}</div>}
    </div>
  )
}
