/**
 * Anotações da página da reunião: blocos, como no Notion. Cada bloco é um campo editável.
 * `/` abre o menu de tipos; "# ", "- " e "[] " no começo também trocam o tipo. Enquanto a
 * reunião grava, o bloco recebe o tempo da gravação em que foi escrito.
 */
import { note, type NoteBlock, type NoteKind } from "../meetingsApi";

export interface NotesHooks {
  /** Agora, se esta reunião está gravando; senão nulo. */
  now: () => string | null;
  /** "04:12" para o horário de um bloco. */
  clock: (iso: string) => string;
  onJump: (iso: string) => void;
  onChange: () => void;
  /** Saiu de um bloco de pergunta: guarda nas perguntas da reunião e marca o bloco com o id. */
  saveQuestion: (b: NoteBlock) => Promise<string | null>;
}

export interface NotesEditor {
  set: (blocks: NoteBlock[]) => void;
  get: () => NoteBlock[];
  /** Acrescenta no fim, antes da linha vazia. */
  append: (b: NoteBlock) => void;
  focusEnd: () => void;
}

const KINDS: { kind: NoteKind; icon: string; label: string; hint: string }[] = [
  { kind: "text", icon: "i-text", label: "Texto", hint: "" },
  { kind: "title", icon: "i-h", label: "Título", hint: "#" },
  { kind: "item", icon: "i-li", label: "Lista", hint: "-" },
  { kind: "todo", icon: "i-todo", label: "A fazer", hint: "[]" },
  { kind: "question", icon: "i-q", label: "Pergunta do cliente", hint: "vai para Perguntas" },
];
const TYPED: Record<string, NoteKind> = { "# ": "title", "- ": "item", "[] ": "todo" };
const svg = (id: string) => `<svg class="i" aria-hidden="true"><use href="#${id}"/></svg>`;
const fold = (s: string) => s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

export function createNotes(host: HTMLElement, hooks: NotesHooks): NotesEditor {
  const data = new WeakMap<HTMLElement, NoteBlock>();
  let slash: { el: HTMLElement; i: number } | null = null;

  const blocks = () => [...host.querySelectorAll<HTMLElement>(".blk")];
  const field = (d: HTMLElement) => d.querySelector<HTMLElement>(".t")!;
  const textOf = (d: HTMLElement) => field(d).textContent ?? "";

  function build(b: NoteBlock): HTMLElement {
    const d = document.createElement("div");
    d.className = "blk";
    d.dataset.k = b.kind;
    data.set(d, b);
    if (b.kind === "todo") {
      const c = document.createElement("input");
      c.type = "checkbox";
      c.checked = b.done;
      c.setAttribute("aria-label", "Feito");
      c.onchange = () => {
        b.done = c.checked;
        hooks.onChange();
      };
      d.append(c);
    }
    if (b.kind === "question") d.innerHTML = svg("i-q");
    const t = document.createElement("div");
    t.className = "t";
    t.contentEditable = "plaintext-only";
    t.textContent = b.text;
    t.setAttribute("role", "textbox");
    t.setAttribute("aria-label", b.kind === "question" ? "Pergunta do cliente" : "Anotação");
    d.append(t);
    paintTime(d);
    return d;
  }

  function paintTime(d: HTMLElement) {
    const b = data.get(d)!;
    if (!b.at || d.querySelector(".at")) return;
    const at = b.at;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "at num";
    btn.textContent = hooks.clock(at);
    btn.title = "Ver a conversa neste momento";
    btn.onclick = () => hooks.onJump(at);
    d.append(btn);
  }

  function stamp(d: HTMLElement) {
    const b = data.get(d)!;
    if (b.at || b.kind === "title" || !b.text.trim()) return;
    b.at = hooks.now();
    paintTime(d);
  }

  function caret(d: HTMLElement, offset: number) {
    const t = field(d);
    t.focus();
    const s = getSelection();
    const r = document.createRange();
    const n = t.firstChild;
    if (n) r.setStart(n, Math.min(offset, n.textContent?.length ?? 0));
    else r.selectNodeContents(t);
    r.collapse(true);
    s?.removeAllRanges();
    s?.addRange(r);
  }
  const toEnd = (d: HTMLElement) => caret(d, textOf(d).length);

  /** Seleção dentro do campo, em caracteres. */
  function selection(t: HTMLElement): [number, number] {
    const r = getSelection()?.rangeCount ? getSelection()!.getRangeAt(0) : null;
    if (!r || !t.contains(r.startContainer)) return [0, 0];
    const before = document.createRange();
    before.selectNodeContents(t);
    before.setEnd(r.startContainer, r.startOffset);
    const start = before.toString().length;
    return [start, start + r.toString().length];
  }

  /** O cursor está na primeira (ou na última) linha visível do campo? */
  function atEdge(t: HTMLElement, side: "top" | "bottom"): boolean {
    const c = getSelection()?.rangeCount ? getSelection()!.getRangeAt(0).getClientRects()[0] : undefined;
    const box = t.getBoundingClientRect();
    if (!c) return true;
    return side === "top" ? c.top - box.top < 12 : box.bottom - c.bottom < 12;
  }

  function setKind(d: HTMLElement, kind: NoteKind, at = textOf(d).length): HTMLElement {
    const b = data.get(d)!;
    b.kind = kind;
    const n = build(b);
    d.replaceWith(n);
    stamp(n);
    caret(n, at);
    hooks.onChange();
    return n;
  }

  function write(d: HTMLElement, text: string) {
    field(d).textContent = text;
    data.get(d)!.text = text;
  }

  // ---------- menu de tipos ----------
  function closeSlash() {
    slash?.el.remove();
    slash = null;
  }
  function openSlash(d: HTMLElement, filter: string) {
    closeSlash();
    const list = KINDS.filter((k) => fold(k.label).includes(fold(filter)));
    if (!list.length) return;
    const el = document.createElement("div");
    el.className = "slash";
    el.setAttribute("role", "listbox");
    el.innerHTML = list.map((k, i) => `<button type="button" class="${i ? "" : "on"}" data-kind="${k.kind}">${svg(k.icon)}${k.label}<small>${k.hint}</small></button>`).join("");
    el.style[innerHeight - d.getBoundingClientRect().bottom > 260 ? "top" : "bottom"] = "100%";
    // O clique não pode tirar o foco do bloco, senão o menu fecharia antes.
    el.onmousedown = (e) => e.preventDefault();
    el.onclick = (e) => {
      const k = (e.target as HTMLElement).closest<HTMLElement>("[data-kind]")?.dataset.kind as NoteKind | undefined;
      if (!k) return;
      closeSlash();
      write(d, "");
      setKind(d, k);
    };
    d.append(el);
    slash = { el, i: 0 };
  }

  // ---------- teclado e digitação ----------
  host.addEventListener("input", (e) => {
    const t = e.target as HTMLElement;
    const d = t.closest<HTMLElement>(".blk");
    if (!d || !t.matches(".t")) return;
    // O navegador deixa um <br> no campo esvaziado: sem tirar, o texto de ajuda não aparece.
    if (!t.textContent) t.replaceChildren();
    const b = data.get(d)!;
    // O WebView troca o último espaço por um que não quebra.
    b.text = (t.textContent ?? "").replace(/\u00a0/g, " ");
    const kind = b.kind === "text" ? TYPED[b.text] : undefined;
    if (kind) {
      write(d, "");
      setKind(d, kind);
      return;
    }
    if (b.text.startsWith("/")) return openSlash(d, b.text.slice(1));
    closeSlash();
    stamp(d);
    hooks.onChange();
  });

  host.addEventListener("keydown", (e) => {
    const t = e.target as HTMLElement;
    const d = t.closest<HTMLElement>(".blk");
    if (!d || !t.matches(".t") || e.isComposing) return;
    if (slash) {
      const bs = [...slash.el.querySelectorAll("button")];
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        slash.i = (slash.i + (e.key === "ArrowDown" ? 1 : bs.length - 1)) % bs.length;
        bs.forEach((b, i) => b.classList.toggle("on", i === slash!.i));
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        bs[slash.i].click();
        return;
      }
      if (e.key === "Escape") {
        e.stopPropagation();
        closeSlash();
        return;
      }
    }
    const b = data.get(d)!;
    const [from, to] = selection(t);
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      if (!b.text && b.kind !== "text") return void setKind(d, "text");
      const rest = b.text.slice(to);
      write(d, b.text.slice(0, from));
      const next = build(note(b.kind === "item" || b.kind === "todo" ? b.kind : "text", rest));
      d.after(next);
      stamp(next);
      caret(next, 0);
      hooks.onChange();
    } else if (e.key === "Backspace" && from === 0 && to === 0) {
      const prev = d.previousElementSibling as HTMLElement | null;
      if (b.kind !== "text") {
        e.preventDefault();
        setKind(d, "text", 0);
      } else if (prev) {
        e.preventDefault();
        const join = textOf(prev).length;
        write(prev, data.get(prev)!.text + b.text);
        d.remove();
        caret(prev, join);
        hooks.onChange();
      }
    } else if (e.key === "ArrowUp" && d.previousElementSibling && atEdge(t, "top")) {
      e.preventDefault();
      toEnd(d.previousElementSibling as HTMLElement);
    } else if (e.key === "ArrowDown" && d.nextElementSibling && atEdge(t, "bottom")) {
      e.preventDefault();
      toEnd(d.nextElementSibling as HTMLElement);
    }
  });

  // Texto de várias linhas vira um bloco por linha.
  host.addEventListener("paste", (e) => {
    const t = e.target as HTMLElement;
    const d = t.closest<HTMLElement>(".blk");
    const lines = (e.clipboardData?.getData("text/plain") ?? "").split(/\r?\n/).filter((l) => l.trim());
    if (!d || lines.length < 2) return;
    e.preventDefault();
    const b = data.get(d)!;
    const [from, to] = selection(t);
    const rest = b.text.slice(to);
    write(d, b.text.slice(0, from) + lines[0]);
    stamp(d);
    let last = d;
    for (const [i, line] of lines.slice(1).entries()) {
      const n = build(note(b.kind === "item" || b.kind === "todo" ? b.kind : "text", line + (i === lines.length - 2 ? rest : "")));
      last.after(n);
      stamp(n);
      last = n;
    }
    caret(last, textOf(last).length - rest.length);
    hooks.onChange();
  });

  host.addEventListener("focusout", (e) => {
    closeSlash();
    const d = (e.target as HTMLElement).closest<HTMLElement>(".blk");
    const b = d && data.get(d);
    if (!b || b.kind !== "question" || !b.text.trim()) return;
    void hooks.saveQuestion(b).then((id) => {
      if (id) hooks.onChange();
    });
  });

  return {
    set(list) {
      closeSlash();
      host.replaceChildren(...(list.length ? list : [note("text", "")]).map((b) => build({ ...b })));
      const last = blocks().at(-1)!;
      if (textOf(last)) last.after(build(note("text", "")));
    },
    get: () => blocks().map((d) => ({ ...data.get(d)! })),
    append(b) {
      const last = blocks().at(-1);
      const n = build({ ...b });
      if (last && !textOf(last)) last.before(n);
      else host.append(n, build(note("text", "")));
    },
    focusEnd: () => {
      const last = blocks().at(-1);
      if (last) toEnd(last);
    },
  };
}
