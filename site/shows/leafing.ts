export const PART = {
  nothing: 0,
  table: 1,
  frontOutside: 2,
  frontInside: 3,
  spine: 4,
  backOutside: 5,
  backInside: 6,
  leafFront: 7,
  leafBack: 8,
  pageEdges: 9,
} as const;

export type Hit = { part: number; leaf: number; u: number; v: number };
export type Point = readonly [number, number];
export type Grab = { sheet: number; reach: number; across: number };
export type SheetCommand = { command: "cover" | "leaf"; values: number[] };

const OUTER_REACH = 0.45;
const BEND = 1.5;
const SKEW = 0.5;
const STIFFNESS = 10;
const FLICK = 2.5;
const REST = 1.0e-3;
const KEY_ACROSS = 0.8;

type Sheet = { turn: number; velocity: number; target: number; lean: number; across: number; held: boolean; dirty: boolean };

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

function backFacing(part: number): boolean {
  return part === PART.frontInside || part === PART.leafBack || part === PART.backOutside;
}

export function spineReach(hit: Hit, mirrored: boolean): number {
  return backFacing(hit.part) !== mirrored ? 1 - hit.u : hit.u;
}

export function alongSpread(pointer: Point, left: Point, spine: Point, right: Point): number {
  const toward = (end: Point): number => {
    const dx = end[0] - spine[0];
    const dy = end[1] - spine[1];
    const length = dx * dx + dy * dy;
    return length > 0 ? ((pointer[0] - spine[0]) * dx + (pointer[1] - spine[1]) * dy) / length : 0;
  };
  const rightward = toward(right);
  return rightward >= 0 ? rightward : -toward(left);
}

export class Leafing {
  readonly leaves: number;
  readonly mirrored: boolean;
  private readonly sheets: Sheet[];
  private lastTime = 0;
  private angularVelocity = 0;

  constructor(leaves: number, mirrored: boolean) {
    this.leaves = leaves;
    this.mirrored = mirrored;
    this.sheets = Array.from({ length: leaves + 1 }, () => ({
      turn: 0,
      velocity: 0,
      target: 0,
      lean: 1,
      across: KEY_ACROSS,
      held: false,
      dirty: true,
    }));
  }

  get turned(): number {
    return this.sheets.filter((sheet) => sheet.target === Math.PI).length;
  }

  get settled(): boolean {
    return this.sheets.every((sheet) => !sheet.held && sheet.turn === sheet.target);
  }

  grab(hit: Hit): Grab | null {
    const sheet = this.sheetOf(hit);
    const reach = spineReach(hit, this.mirrored);
    if (sheet === null || reach < OUTER_REACH) {
      return null;
    }
    const forward = !backFacing(hit.part);
    this.sheets.forEach((other, index) => {
      if (forward ? index < sheet : index > sheet) {
        this.aim(other, forward ? Math.PI : 0, forward ? 1 : -1);
      }
    });
    const held = this.at(sheet);
    held.held = true;
    held.velocity = 0;
    held.lean = forward ? 1 : -1;
    held.across = hit.v;
    this.angularVelocity = 0;
    this.lastTime = 0;
    return { sheet, reach, across: hit.v };
  }

  follow(grab: Grab, along: number, nowMs: number): void {
    const sheet = this.at(grab.sheet);
    const turn = Math.acos(clamp(along / grab.reach, -1, 1));
    if (this.lastTime > 0 && nowMs > this.lastTime) {
      const seconds = (nowMs - this.lastTime) / 1000;
      this.angularVelocity = (turn - sheet.turn) / seconds;
    }
    this.lastTime = nowMs;
    sheet.turn = turn;
    sheet.dirty = true;
  }

  release(grab: Grab, clicked: boolean | null): void {
    const sheet = this.at(grab.sheet);
    sheet.held = false;
    sheet.velocity = this.angularVelocity;
    const flicked = Math.abs(this.angularVelocity) > FLICK;
    const dropped = flicked ? this.angularVelocity > 0 : sheet.turn > Math.PI / 2;
    this.aim(sheet, (clicked ?? dropped) ? Math.PI : 0, sheet.lean);
  }

  isTurned(sheet: number): boolean {
    return this.at(sheet).turn > Math.PI / 2;
  }

  turn(direction: 1 | -1): boolean {
    const index = direction > 0 ? this.turned : this.turned - 1;
    if (index < 0 || index >= this.sheets.length) {
      return false;
    }
    const sheet = this.at(index);
    sheet.across = KEY_ACROSS;
    this.aim(sheet, direction > 0 ? Math.PI : 0, direction);
    return true;
  }

  closeAll(): void {
    this.sheets.forEach((sheet) => this.aim(sheet, 0, -1));
  }

  step(seconds: number): void {
    const dt = clamp(seconds, 0, 1 / 20);
    for (const sheet of this.sheets) {
      if (sheet.held || (sheet.turn === sheet.target && sheet.velocity === 0)) {
        continue;
      }
      const pull = STIFFNESS * STIFFNESS * (sheet.target - sheet.turn) - 2 * STIFFNESS * sheet.velocity;
      sheet.velocity += pull * dt;
      sheet.turn = clamp(sheet.turn + sheet.velocity * dt, 0, Math.PI);
      if (Math.abs(sheet.turn - sheet.target) < REST && Math.abs(sheet.velocity) < STIFFNESS * REST) {
        sheet.turn = sheet.target;
        sheet.velocity = 0;
      }
      sheet.dirty = true;
    }
  }

  drain(): SheetCommand[] {
    const commands: SheetCommand[] = [];
    this.sheets.forEach((sheet, index) => {
      if (!sheet.dirty) {
        return;
      }
      sheet.dirty = false;
      if (index === 0) {
        commands.push({ command: "cover", values: [sheet.turn] });
        return;
      }
      const lift = Math.sin(sheet.turn);
      commands.push({
        command: "leaf",
        values: [index - 1, sheet.turn, sheet.lean * BEND * lift, SKEW * (1 - 2 * sheet.across) * lift],
      });
    });
    return commands;
  }

  private aim(sheet: Sheet, target: number, lean: number): void {
    if (sheet.target !== target || sheet.turn !== target) {
      sheet.target = target;
      sheet.lean = lean;
      sheet.dirty = true;
    }
  }

  private at(index: number): Sheet {
    const sheet = this.sheets[index];
    if (sheet === undefined) {
      throw new Error(`sheet ${index} is outside 0..${this.sheets.length - 1}`);
    }
    return sheet;
  }

  private sheetOf(hit: Hit): number | null {
    switch (hit.part) {
      case PART.frontOutside:
      case PART.frontInside:
        return 0;
      case PART.leafFront:
      case PART.leafBack:
        return hit.leaf >= 0 && hit.leaf < this.leaves ? hit.leaf + 1 : null;
      default:
        return null;
    }
  }
}
