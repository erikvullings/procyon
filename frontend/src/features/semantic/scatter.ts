import m, { type FactoryComponent } from 'mithril';
import {
  pickPoint,
  resolveColour,
  type ScatterGeometry,
  themeColour,
  toScreen,
} from './themes-model';

/** Selection on the map: a cluster number, `null` for the "no theme" bucket, or nothing. */
export type ClusterSelection = number | null | undefined;

/** What the map needs of a point: its position and the cluster that colours it. */
export interface ScatterPoint {
  readonly x: number;
  readonly y: number;
  readonly theme?: number | null | undefined;
}

const MAP_HEIGHT = 420;
const MAP_PADDING = 14;
const HIT_RADIUS = 9;

export interface ScatterAttrs<P extends ScatterPoint> {
  readonly points: readonly P[];
  readonly selected: ClusterSelection;
  readonly hovered: P | undefined;
  readonly onHover: (point: P | undefined) => void;
  readonly onPick: (point: P) => void;
}

/** Canvas scatter: thousands of points without one DOM node per point. */
export function createScatter<P extends ScatterPoint>(): FactoryComponent<ScatterAttrs<P>> {
  return () => {
    let canvas: HTMLCanvasElement | undefined;

    function geometry(element: HTMLCanvasElement): ScatterGeometry {
      return { width: element.clientWidth, height: MAP_HEIGHT, padding: MAP_PADDING };
    }

    function draw(attrs: ScatterAttrs<P>): void {
      if (canvas === undefined) return;
      const width = canvas.clientWidth;
      if (width === 0) return;
      const ratio = window.devicePixelRatio || 1;
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(MAP_HEIGHT * ratio);
      const context = canvas.getContext('2d');
      if (context === null) return;
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      context.clearRect(0, 0, width, MAP_HEIGHT);
      const frame = geometry(canvas);
      const drawPoint = (point: P, emphasised: boolean): void => {
        const { px, py } = toScreen(point, frame);
        context.beginPath();
        context.arc(px, py, emphasised ? 4.5 : 3, 0, Math.PI * 2);
        context.fill();
      };
      const colours = new Map<string, string>();
      const colourOf = (theme: number | null | undefined): string => {
        const key = themeColour(theme);
        let resolved = colours.get(key);
        if (resolved === undefined) {
          resolved = resolveColour(key, canvas as HTMLCanvasElement);
          colours.set(key, resolved);
        }
        return resolved;
      };
      const matches = (point: P): boolean =>
        attrs.selected === undefined || (point.theme ?? null) === attrs.selected;
      context.globalAlpha = attrs.selected === undefined ? 0.85 : 0.18;
      for (const point of attrs.points) {
        if (matches(point)) continue;
        context.fillStyle = colourOf(point.theme);
        drawPoint(point, false);
      }
      context.globalAlpha = 0.95;
      for (const point of attrs.points) {
        if (!matches(point)) continue;
        context.fillStyle = colourOf(point.theme);
        drawPoint(point, attrs.selected !== undefined);
      }
      if (attrs.hovered !== undefined) {
        const { px, py } = toScreen(attrs.hovered, frame);
        context.globalAlpha = 1;
        context.lineWidth = 2;
        context.strokeStyle = getComputedStyle(canvas).color || 'CanvasText';
        context.beginPath();
        context.arc(px, py, 7, 0, Math.PI * 2);
        context.stroke();
      }
    }

    function locate(
      event: PointerEvent,
      attrs: ScatterAttrs<P>,
    ): { readonly point: P | undefined } {
      if (canvas === undefined) return { point: undefined };
      const rect = canvas.getBoundingClientRect();
      return {
        point: pickPoint(
          attrs.points,
          event.clientX - rect.left,
          event.clientY - rect.top,
          geometry(canvas),
          HIT_RADIUS,
        ),
      };
    }

    return {
      oncreate: ({ dom, attrs }) => {
        canvas = dom as HTMLCanvasElement;
        draw(attrs);
      },
      onupdate: ({ attrs }) => draw(attrs),
      view: ({ attrs }) =>
        m('canvas.fm-themes-map-canvas', {
          // Every map has a list view of the same points; the canvas adds nothing to read.
          'aria-hidden': 'true',
          style: { height: `${MAP_HEIGHT}px` },
          onpointermove: (event: PointerEvent) => {
            const { point } = locate(event, attrs);
            if (point !== attrs.hovered) attrs.onHover(point);
          },
          onpointerleave: () => attrs.onHover(undefined),
          onclick: (event: PointerEvent) => {
            const { point } = locate(event, attrs);
            if (point !== undefined) attrs.onPick(point);
          },
        }),
    };
  };
}
