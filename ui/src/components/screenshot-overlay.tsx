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
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { useLocale } from "../lib/locale"
import {
  cancelScreenshot,
  finishScreenshot,
  saveScreenshot,
  screenshotFrame,
  screenshotImage,
  type ScreenshotFrame,
} from "../lib/screenshot"
import {
  boundsAt,
  clamp,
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

interface LoadedFrame {
  bitmap: ImageBitmap
  info: ScreenshotFrame
}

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

type Drag =
  | { kind: 'select'; anchor: Point; bounds: Bounds }
  | { kind: 'move'; origin: Point; base: Rect; bounds: Bounds }
  | { kind: 'resize'; origin: Point; base: Rect; handle: Handle; bounds: Bounds }
  | { kind: 'draw'; origin: Point }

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
  frame: LoadedFrame,
) {
  const rect = mosaicGrid(
    annotationBounds(annotation),
    Math.max(MOSAIC_BLOCK, annotation.width),
  )
  const viewWidth = window.innerWidth
  const viewHeight = window.innerHeight
  const scaleX = frame.info.width / viewWidth
  const scaleY = frame.info.height / viewHeight
  const block = Math.max(MOSAIC_BLOCK, annotation.width)

  const sourceX = clamp(rect.x * scaleX, 0, frame.info.width)
  const sourceY = clamp(rect.y * scaleY, 0, frame.info.height)
  const sourceRight = clamp((rect.x + rect.width) * scaleX, 0, frame.info.width)
  const sourceBottom = clamp((rect.y + rect.height) * scaleY, 0, frame.info.height)
  if (sourceRight - sourceX < 1 || sourceBottom - sourceY < 1) return

  const scratch = mosaicScratch ?? document.createElement('canvas')
  mosaicScratch = scratch
  scratch.width = Math.max(1, Math.round(rect.width / block))
  scratch.height = Math.max(1, Math.round(rect.height / block))
  const scratchCtx = scratch.getContext('2d')
  if (!scratchCtx) return
  scratchCtx.imageSmoothingEnabled = true
  scratchCtx.drawImage(
    frame.bitmap,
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
  frame: LoadedFrame,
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
      drawMosaic(ctx, annotation, frame)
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

export function ScreenshotOverlay() {
  const { t } = useLocale()
  const baseRef = useRef<HTMLCanvasElement>(null)
  const annotateRef = useRef<HTMLCanvasElement>(null)
  const uiRef = useRef<HTMLCanvasElement>(null)
  const toolbarRef = useRef<HTMLDivElement>(null)

  const [frame, setFrame] = useState<LoadedFrame | null>(null)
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
  const [, setSizeTick] = useState(0)

  const drag = useRef<Drag | null>(null)
  const draftRef = useRef<Annotation | null>(null)
  const textRef = useRef<{ point: Point; value: string } | null>(null)
  const busy = useRef(false)

  // Tells the Rust-side Escape fallback that this page owns the keyboard.
  useEffect(() => {
    ;(window as unknown as Record<string, boolean>).__XGRASS_SCREENSHOT_READY = true
  }, [])

  const drawBase = useCallback(() => {
    const canvas = baseRef.current
    const current = frame
    if (!canvas || !current) return
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    ctx.setTransform(1, 0, 0, 1, 0, 0)
    ctx.clearRect(0, 0, canvas.width, canvas.height)
    ctx.imageSmoothingEnabled = false
    ctx.drawImage(current.bitmap, 0, 0, canvas.width, canvas.height)
  }, [frame])

  const drawAnnotations = useCallback(() => {
    const canvas = annotateRef.current
    const current = frame
    if (!canvas || !current) return
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const scaleX = canvas.width / window.innerWidth
    const scaleY = canvas.height / window.innerHeight
    ctx.setTransform(scaleX, 0, 0, scaleY, 0, 0)
    ctx.clearRect(0, 0, window.innerWidth, window.innerHeight)
    ctx.imageSmoothingEnabled = true

    const clip = selection ?? undefined
    for (const annotation of annotations) {
      drawAnnotation(ctx, clip ? { ...annotation, clip } : annotation, current)
    }
    if (draft) drawAnnotation(ctx, clip ? { ...draft, clip } : draft, current)
    // Boxed here so the drawing helpers stay outside React and testable.
  }, [annotations, draft, frame, selection])

  const drawUi = useCallback(() => {
    const canvas = uiRef.current
    if (!canvas) return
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
      // WeChat dims the frozen desktop until a region is chosen.
      ctx.fillStyle = 'rgba(0, 0, 0, 0.45)'
      ctx.fillRect(0, 0, viewWidth, viewHeight)
      return
    }

    // Dim everything except the selection; the frozen frame stays readable.
    ctx.fillStyle = 'rgba(0, 0, 0, 0.45)'
    const right = rect.x + rect.width
    const bottom = rect.y + rect.height
    ctx.fillRect(0, 0, viewWidth, Math.max(0, rect.y))
    ctx.fillRect(0, bottom, viewWidth, Math.max(0, viewHeight - bottom))
    ctx.fillRect(0, rect.y, Math.max(0, rect.x), rect.height)
    ctx.fillRect(right, rect.y, Math.max(0, viewWidth - right), rect.height)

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
  }, [dragRect, selection])

  const resizeCanvases = useCallback(() => {
    const base = baseRef.current
    const annotate = annotateRef.current
    if (!base || !annotate || !frame) return
    if (base.width !== frame.info.width || base.height !== frame.info.height) {
      base.width = frame.info.width
      base.height = frame.info.height
      annotate.width = frame.info.width
      annotate.height = frame.info.height
    }
    drawBase()
    drawAnnotations()
    drawUi()
    setSizeTick((tick) => tick + 1)
  }, [drawAnnotations, drawBase, drawUi, frame])

  useEffect(() => {
    resizeCanvases()
    window.addEventListener('resize', resizeCanvases)
    return () => window.removeEventListener('resize', resizeCanvases)
  }, [resizeCanvases])

  useEffect(() => {
    drawAnnotations()
  }, [drawAnnotations])

  useEffect(() => {
    drawUi()
  }, [drawUi])

  const load = useCallback(async () => {
    const info = await screenshotFrame()
    if (!info) return
    try {
      const buffer = await screenshotImage()
      const bitmap = await createImageBitmap(new Blob([buffer], { type: 'image/png' }))
      setFrame((previous) => {
        previous?.bitmap.close()
        return { bitmap, info }
      })
      setSelection(null)
      setDragRect(null)
      setAnnotations([])
      setDraft(null)
      draftRef.current = null
      setHover(null)
      setTextInput(null)
      textRef.current = null
      setTool('none')
      setColor(COLORS[0])
      setThickness(1)
      setError(null)
      setPlaced(false)
    } catch (cause) {
      setError(String(cause))
    }
  }, [])

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    void import('@tauri-apps/api/event')
      .then(({ listen }) =>
        Promise.all([
          listen('screenshot-ready', () => {
            void load()
          }),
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
        // Covers a capture that landed while the listeners were being wired.
        void load()
      })
      .catch(() => {})
    // A hotkey can arrive before this webview subscribed to the event.
    void load()
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [load])

  useEffect(() => {
    if (!error) return
    const timer = window.setTimeout(() => setError(null), 4000)
    return () => window.clearTimeout(timer)
  }, [error])

  const scaleX = frame ? frame.info.width / window.innerWidth : 1
  const scaleY = frame ? frame.info.height / window.innerHeight : 1

  const monitorBounds = useCallback((): Bounds[] => {
    if (!frame) return [{ x: 0, y: 0, width: window.innerWidth, height: window.innerHeight }]
    return frame.info.monitors.map((monitor) => ({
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
    event.currentTarget.setPointerCapture(event.pointerId)

    if (selection) {
      const handle = hitHandle(point, selection)
      if (handle) {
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
          drag.current = {
            kind: 'move',
            origin: point,
            base: selection,
            bounds: boundsFor(point),
          }
          return
        }
        if (tool === 'text') {
          openText(point)
          return
        }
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

    // Outside any selection: drag a fresh one on the monitor it starts on.
    drag.current = { kind: 'select', anchor: point, bounds: boundsFor(point) }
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
      setDragRect(selectionFromDrag(state.anchor, point, state.bounds))
      return
    }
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

    if (state.kind === 'select') {
      const rect = selectionFromDrag(
        state.anchor,
        { x: event.clientX, y: event.clientY },
        state.bounds,
      )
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

  const compose = useCallback(async (): Promise<Uint8Array | null> => {
    const base = baseRef.current
    const annotate = annotateRef.current
    if (!selection || !base || !annotate) return null
    const scaleToBitmapX = base.width / window.innerWidth
    const scaleToBitmapY = base.height / window.innerHeight
    const crop = pixelCrop(
      selection,
      scaleToBitmapX,
      scaleToBitmapY,
      base.width,
      base.height,
    )
    const output = document.createElement('canvas')
    output.width = crop.width
    output.height = crop.height
    const ctx = output.getContext('2d')
    if (!ctx) return null
    ctx.drawImage(
      base,
      crop.x,
      crop.y,
      crop.width,
      crop.height,
      0,
      0,
      crop.width,
      crop.height,
    )
    ctx.drawImage(
      annotate,
      crop.x,
      crop.y,
      crop.width,
      crop.height,
      0,
      0,
      crop.width,
      crop.height,
    )
    const blob = await new Promise<Blob | null>((resolve) => {
      output.toBlob(resolve, 'image/png')
    })
    if (!blob) return null
    return new Uint8Array(await blob.arrayBuffer())
  }, [selection])

  const finish = useCallback(async () => {
    if (busy.current || !selection) return
    busy.current = true
    try {
      const png = await compose()
      if (png) await finishScreenshot(png)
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
      const png = await compose()
      if (png) await saveScreenshot(png)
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
  }, [selection, tool])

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
      onPointerCancel={onPointerUp}
      onContextMenu={(event) => {
        event.preventDefault()
        cancel()
      }}
    >
      <canvas ref={baseRef} className="ss-layer" />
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
          onPointerDown={(event) => event.stopPropagation()}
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
          className="ss-text"
          style={{
            left: handleText.point.x,
            top: handleText.point.y,
            color,
            fontSize: TEXT_SIZES[thickness],
          }}
          value={handleText.value}
          autoFocus
          spellCheck={false}
          placeholder={t('screenshot.textPlaceholder')}
          onChange={(event) => updateText(event.target.value)}
          onPointerDown={(event) => event.stopPropagation()}
          onKeyDown={(event) => {
            event.stopPropagation()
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
          onBlur={commitText}
        />
      )}

      {error && <div className="ss-error">{error}</div>}
    </div>
  )
}
