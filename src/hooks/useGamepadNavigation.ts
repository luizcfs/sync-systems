import { useCallback, useEffect, useRef, useState } from "react";
import type { RefObject } from "react";

/**
 * Navegação de console para o Modo Gaming (Steam Deck / gamescope).
 *
 * - Web Gamepad API nativa (`navigator.getGamepads()`) via `requestAnimationFrame`, sem dependências;
 * - Teclado equivalente (Setas, Enter = A, Esc/Backspace = B, X, Y/R, Q/[ = L1, E/] = R1);
 * - Foco declarativo: qualquer elemento com `data-gamepad-focusable="true"` participa da navegação
 *   espacial (D-Pad / analógico). O foco é o foco REAL do DOM, então Touch, Mouse, Teclado e Controle
 *   convivem sem estado paralelo;
 * - O loop é pausado (rAF cancelado) quando `enabled === false`, `document.hidden` ou a janela perde o
 *   foco — evita double-input enquanto o Moonlight estiver na frente dentro do gamescope.
 */

export type GamepadDirection = "up" | "down" | "left" | "right";
export type GamepadButton = GamepadDirection | "a" | "b" | "x" | "y" | "l1" | "r1" | "start" | "select";

export interface GamepadNavigationOptions {
  /** Quando false o loop de polling e o teclado ficam completamente pausados. */
  enabled: boolean;
  /** Raiz cujos descendentes `data-gamepad-focusable="true"` são navegáveis. */
  rootRef: RefObject<HTMLElement | null>;
  /**
   * Chamado a cada botão (borda de subida, ou repetição em direcionais).
   * Retorne `true` para indicar que tratou o botão e suprimir o comportamento padrão
   * (direcionais = mover foco espacial; A = clicar no elemento focado).
   */
  onButton?: (button: GamepadButton) => boolean | void;
}

export interface GamepadNavigationState {
  /** Algum controle conectado e reportando via Gamepad API. */
  connected: boolean;
  /** Leitura de entrada pausada (desabilitado, janela oculta ou sem foco). */
  paused: boolean;
}

export const GAMEPAD_FOCUSABLE_SELECTOR = '[data-gamepad-focusable="true"]';
export const GAMEPAD_AUTOFOCUS_SELECTOR = '[data-gamepad-autofocus="true"]';

const AXIS_DEADZONE = 0.45;
const REPEAT_COOLDOWN_MS = 180;
/** Atraso antes da 1ª repetição ao segurar o direcional (evita pular itens num toque longo). */
const FIRST_REPEAT_DELAY_MS = REPEAT_COOLDOWN_MS * 2;
const BUTTON_PRESS_THRESHOLD = 0.5;

/** Layout "standard" da Gamepad API (Steam Input expõe o Deck como controle padrão Xbox). */
const STANDARD_BUTTON_MAP: ReadonlyArray<readonly [number, GamepadButton]> = [
  [0, "a"],
  [1, "b"],
  [2, "x"],
  [3, "y"],
  [4, "l1"],
  [5, "r1"],
  [8, "select"],
  [9, "start"],
  [12, "up"],
  [13, "down"],
  [14, "left"],
  [15, "right"],
];

const KEYBOARD_MAP: Readonly<Record<string, GamepadButton>> = {
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  Enter: "a",
  Escape: "b",
  Backspace: "b",
  x: "x",
  X: "x",
  y: "y",
  Y: "y",
  r: "y",
  R: "y",
  q: "l1",
  Q: "l1",
  "[": "l1",
  e: "r1",
  E: "r1",
  "]": "r1",
};

export function isDirection(button: GamepadButton): button is GamepadDirection {
  return button === "up" || button === "down" || button === "left" || button === "right";
}

function isElementNavigable(el: HTMLElement): boolean {
  if (el.getClientRects().length === 0) return false;
  if (el.getAttribute("aria-disabled") === "true") return false;
  if ((el as HTMLButtonElement).disabled === true) return false;
  return true;
}

export function getGamepadFocusables(root: HTMLElement): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(GAMEPAD_FOCUSABLE_SELECTOR)).filter(
    isElementNavigable
  );
}

export function focusGamepadElement(el: HTMLElement): void {
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
}

/** Foca o `data-gamepad-autofocus` da raiz (se houver) ou o primeiro focável. */
export function focusFirstGamepadElement(root: HTMLElement): boolean {
  const items = getGamepadFocusables(root);
  if (items.length === 0) return false;
  const preferred = items.find((el) => el.matches(GAMEPAD_AUTOFOCUS_SELECTOR)) ?? items[0];
  focusGamepadElement(preferred);
  return true;
}

/** Navegação espacial simples pelo centro geométrico dos elementos focáveis. */
export function moveGamepadFocus(root: HTMLElement, direction: GamepadDirection): boolean {
  const items = getGamepadFocusables(root);
  if (items.length === 0) return false;

  const active = document.activeElement;
  const current = active instanceof HTMLElement && items.includes(active) ? active : null;
  if (!current) {
    return focusFirstGamepadElement(root);
  }

  const from = current.getBoundingClientRect();
  const fromX = from.left + from.width / 2;
  const fromY = from.top + from.height / 2;
  const vertical = direction === "up" || direction === "down";

  let best: HTMLElement | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const el of items) {
    if (el === current) continue;
    const r = el.getBoundingClientRect();
    const dx = r.left + r.width / 2 - fromX;
    const dy = r.top + r.height / 2 - fromY;

    let primary = 0;
    switch (direction) {
      case "up":
        primary = -dy;
        break;
      case "down":
        primary = dy;
        break;
      case "left":
        primary = -dx;
        break;
      case "right":
        primary = dx;
        break;
    }
    if (primary <= 1) continue;

    const secondary = vertical ? Math.abs(dx) : Math.abs(dy);
    const overlaps = vertical
      ? r.right > from.left && r.left < from.right
      : r.bottom > from.top && r.top < from.bottom;
    const score = primary + secondary * (overlaps ? 0.35 : 2.5);

    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  if (!best) return false;
  focusGamepadElement(best);
  return true;
}

function readInitialVisible(): boolean {
  if (typeof document === "undefined") return false;
  return !document.hidden;
}

function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

export function useGamepadNavigation({
  enabled,
  rootRef,
  onButton,
}: GamepadNavigationOptions): GamepadNavigationState {
  const onButtonRef = useRef(onButton);
  onButtonRef.current = onButton;

  const [connected, setConnected] = useState(false);
  const connectedRef = useRef(false);
  // Inicia ativo sempre que !document.hidden (no WebKitGTK/gamescope document.hasFocus() começa false até 1º clique de mouse!)
  const [windowActive, setWindowActive] = useState<boolean>(readInitialVisible);

  const updateConnected = useCallback((value: boolean) => {
    if (connectedRef.current !== value) {
      connectedRef.current = value;
      setConnected(value);
    }
  }, []);

  const dispatch = useCallback(
    (button: GamepadButton) => {
      const root = rootRef.current;
      if (!root) return;
      if (onButtonRef.current?.(button) === true) return;

      if (isDirection(button)) {
        moveGamepadFocus(root, button);
        return;
      }
      if (button === "a") {
        const active = document.activeElement;
        if (active instanceof HTMLElement && root.contains(active) && active.matches(GAMEPAD_FOCUSABLE_SELECTOR)) {
          active.click();
        } else {
          focusFirstGamepadElement(root);
        }
      }
    },
    [rootRef]
  );

  // Rastreia visibilidade/foco da janela sem depender de document.hasFocus() no boot (evita travar controle no gamescope).
  useEffect(() => {
    const onVisibility = () => setWindowActive(!document.hidden);
    const onFocus = () => setWindowActive(true);
    const onBlur = () => setWindowActive(false);
    const markActive = () => {
      if (!document.hidden) setWindowActive(true);
    };
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    window.addEventListener("pointerdown", markActive, true);
    window.addEventListener("keydown", markActive, true);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("pointerdown", markActive, true);
      window.removeEventListener("keydown", markActive, true);
    };
  }, []);

  // Conexão/desconexão de controles (mantém o indicador correto mesmo com o loop pausado).
  useEffect(() => {
    if (typeof navigator.getGamepads !== "function") return;
    const refresh = () => {
      const pads = navigator.getGamepads();
      updateConnected(pads.some((p) => p !== null && p.connected));
    };
    refresh();
    window.addEventListener("gamepadconnected", refresh);
    window.addEventListener("gamepaddisconnected", refresh);
    return () => {
      window.removeEventListener("gamepadconnected", refresh);
      window.removeEventListener("gamepaddisconnected", refresh);
    };
  }, [updateConnected]);

  const active = enabled && windowActive;

  // Teclado equivalente.
  useEffect(() => {
    if (!active) return;
    let lastRepeatAt = 0;

    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.ctrlKey || ev.metaKey || ev.altKey) return;
      const button = KEYBOARD_MAP[ev.key];
      if (!button) return;
      if (isTypingTarget(ev.target) && ev.key !== "Escape") return;

      if (ev.repeat) {
        if (!isDirection(button)) {
          ev.preventDefault();
          return;
        }
        const now = performance.now();
        if (now - lastRepeatAt < REPEAT_COOLDOWN_MS) {
          ev.preventDefault();
          return;
        }
        lastRepeatAt = now;
      }

      // Evita scroll nativo das setas, clique nativo duplicado do Enter e "voltar" do Backspace.
      ev.preventDefault();
      dispatch(button);
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [active, dispatch]);

  // Polling do Gamepad via requestAnimationFrame — só existe enquanto ativo.
  useEffect(() => {
    if (!active || typeof navigator.getGamepads !== "function") return;

    let rafHandle = 0;
    let primed = false;
    let previous = new Set<GamepadButton>();
    const pressedAt = new Map<GamepadButton, number>();
    const lastFiredAt = new Map<GamepadButton, number>();

    const tick = (now: number) => {
      if (document.hidden) {
        rafHandle = 0;
        return; // o efeito reinicia o loop quando a janela voltar (windowActive)
      }
      rafHandle = window.requestAnimationFrame(tick);

      const current = new Set<GamepadButton>();
      let anyPad = false;
      for (const pad of navigator.getGamepads()) {
        if (!pad || !pad.connected) continue;
        anyPad = true;
        for (const [index, name] of STANDARD_BUTTON_MAP) {
          const btn = pad.buttons[index];
          if (btn && (btn.pressed || btn.value > BUTTON_PRESS_THRESHOLD)) current.add(name);
        }
        const ax = pad.axes[0] ?? 0;
        const ay = pad.axes[1] ?? 0;
        if (ax <= -AXIS_DEADZONE) current.add("left");
        else if (ax >= AXIS_DEADZONE) current.add("right");
        if (ay <= -AXIS_DEADZONE) current.add("up");
        else if (ay >= AXIS_DEADZONE) current.add("down");
      }
      updateConnected(anyPad);

      // 1º frame após (re)ativar: botões já segurados (ex.: o "A" que abriu o Moonlight) são ignorados
      // até serem soltos, evitando disparos fantasmas ao retomar.
      if (!primed) {
        primed = true;
        previous = current;
        return;
      }

      for (const button of current) {
        if (!previous.has(button)) {
          pressedAt.set(button, now);
          lastFiredAt.set(button, now);
          dispatch(button);
        } else if (isDirection(button)) {
          const heldFor = now - (pressedAt.get(button) ?? now);
          const sinceLast = now - (lastFiredAt.get(button) ?? now);
          if (heldFor >= FIRST_REPEAT_DELAY_MS && sinceLast >= REPEAT_COOLDOWN_MS) {
            lastFiredAt.set(button, now);
            dispatch(button);
          }
        }
      }
      previous = current;
    };

    rafHandle = window.requestAnimationFrame(tick);
    return () => {
      if (rafHandle !== 0) window.cancelAnimationFrame(rafHandle);
      rafHandle = 0;
    };
  }, [active, dispatch, updateConnected]);

  return { connected, paused: !active };
}
