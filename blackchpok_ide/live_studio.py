"""Read-only Live Studio window: actual queue and background session states.

No fake activity, model execution, DB access, thumbnail decoding or spending
on the Tk event thread. The graph uses bounded static layout and redraws only
on snapshot changes. Existing Task Center owns local task commands.
"""
from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from . import theme
from .live_studio_state import local_snapshot, mixed_snapshot

LABELS = {
    "local_task":"Завдання агента","code":"Код","vision":"Vision","ocr":"OCR",
    "image_generate":"Генерація графіки","image_edit":"Редагування графіки",
    "visual_qa":"Візуальна перевірка","assemble":"Складання",
    "preview":"Попередній перегляд","final_verify":"Фінальна перевірка",
}
STATES = {
    "waiting":"Очікує","analyzing":"Аналіз","running":"Виконується",
    "checking":"Перевірка","done":"Завершено в черзі","failed":"Помилка",
    "paused":"Пауза","canceled":"Скасовано","unknown":"Невідомо",
    "assigned":"Призначено","verified":"Перевірено",
}
SESSION_STATES = {
    "no_chat":"Відкрийте чат для перегляду його завдань.",
    "limit":"Черга завелика для цього огляду. Відкрийте Центр завдань.",
    "unavailable":"Немає опублікованого мережевого стану.",
    "observed":"Поточний знімок стану","paused":"Пауза",
    "blocked":"Заблоковано","error":"Помилка сесії","canceled":"Скасовано",
    "mixed_claims_complete":"Зафіксовано перевірені твердження; не доставка чи оплата.",
    "network_wait":"Очікування мережі","stopped":"Сесію зупинено",
    "terminal":"Останній стан сесії","waiting":"Очікування",
}


class LiveStudio(tk.Frame):
    def __init__(self,master,*,queue,chat_id_provider,open_tasks):
        super().__init__(master,bg=theme.BG)
        self.queue=queue
        self.chat_id_provider=chat_id_provider
        self._session=None
        self._timer=None
        self._signature=None
        self._source=tk.StringVar(value="local")
        self._header=tk.StringVar(value="Live Studio")
        self._summary=tk.StringVar()
        self._detail=tk.StringVar()
        self._cost=tk.StringVar()
        head=tk.Frame(self,bg=theme.BG)
        head.pack(fill="x",padx=20,pady=(18,6))
        tk.Label(head,text="Live Studio",font=("TkDefaultFont",19,"bold"),
                 bg=theme.BG,fg=theme.FG).pack(side="left")
        ttk.Button(head,text="Центр завдань",command=open_tasks).pack(side="right")
        modes=tk.Frame(self,bg=theme.BG)
        modes.pack(fill="x",padx=20,pady=4)
        ttk.Radiobutton(modes,text="Поточний чат",variable=self._source,
                        value="local",command=self.refresh).pack(side="left")
        self._remote=ttk.Radiobutton(modes,text="Мережева сесія (testnet)",
                         variable=self._source,value="mixed",command=self.refresh,state="disabled")
        self._remote.pack(side="left",padx=12)
        tk.Label(self,textvariable=self._summary,bg=theme.BG,fg=theme.FG,
                 font=("TkDefaultFont",12,"bold"),anchor="w").pack(fill="x",padx=20,pady=(8,3))
        self._progress=ttk.Progressbar(self,maximum=1,value=0,mode="determinate")
        self._progress.pack(fill="x",padx=20,pady=4)
        tk.Label(self,textvariable=self._detail,bg=theme.BG,fg=theme.FG_DIM,
                 anchor="w",justify="left",wraplength=620).pack(fill="x",padx=20,pady=4)
        tk.Label(self,textvariable=self._cost,bg=theme.BG,fg=theme.FG_DIM,
                 anchor="w",justify="left",wraplength=620).pack(fill="x",padx=20)
        body=tk.Frame(self,bg=theme.BG_CARD)
        body.pack(fill="both",expand=True,padx=20,pady=(8,16))
        body.rowconfigure(0,weight=1)
        body.columnconfigure(0,weight=1)
        self.canvas=tk.Canvas(body,bg=theme.BG_CARD,highlightthickness=0,
                              takefocus=True)
        self.canvas.grid(row=0,column=0,sticky="nsew")
        xbar=ttk.Scrollbar(body,orient="horizontal",command=self.canvas.xview)
        ybar=ttk.Scrollbar(body,orient="vertical",command=self.canvas.yview)
        xbar.grid(row=1,column=0,sticky="ew")
        ybar.grid(row=0,column=1,sticky="ns")
        self.canvas.configure(xscrollcommand=xbar.set,yscrollcommand=ybar.set)
        for key,action in (("<Left>",lambda:self.canvas.xview_scroll(-1,"units")),
                           ("<Right>",lambda:self.canvas.xview_scroll(1,"units")),
                           ("<Up>",lambda:self.canvas.yview_scroll(-1,"units")),
                           ("<Down>",lambda:self.canvas.yview_scroll(1,"units"))):
            self.canvas.bind(key,lambda e,a=action:a())
        self.bind("<Map>",self._mapped,add="+")
        self.bind("<Unmap>",self._unmapped,add="+")
        self.bind("<Destroy>",self._destroyed,add="+")

    def attach_session(self,session):
        """Explicit local host attachment; never start or stop a session here."""
        if session is not None:
            from .codemesh_session import MeshSession
            from .codemesh_mixed_coordinator import MixedCoordinator
            if not isinstance(session,MeshSession) or not isinstance(session.coordinator,MixedCoordinator):
                raise ValueError("Expected existing mixed session")
        self._session=session
        self._remote.configure(state="normal" if session is not None else "disabled")
        if session is None:
            self._source.set("local")
        self._signature=None
        self.refresh()

    def _mapped(self,event):
        if event.widget is self:
            self._schedule()

    def _unmapped(self,event):
        if event.widget is self:
            self._cancel_timer()

    def _destroyed(self,event):
        if event.widget is self:
            self._cancel_timer()

    def _cancel_timer(self):
        if self._timer is not None:
            try:
                self.after_cancel(self._timer)
            except tk.TclError:
                pass
            self._timer=None

    def _visible(self):
        return self.winfo_viewable() and self.winfo_toplevel().state() not in ("withdrawn","iconic")

    def _schedule(self):
        self._cancel_timer()
        if self._visible():
            self.refresh()
            self._timer=self.after(500,self._schedule)

    def refresh(self):
        if not self._visible():
            return
        try:
            if self._source.get()=="mixed" and self._session is not None:
                snapshot=mixed_snapshot(self._session.snapshot())
            else:
                snapshot=local_snapshot(self.queue,self.chat_id_provider())
        except (ValueError,TypeError,AttributeError,KeyError):
            self._signature=None
            self._summary.set("Стан недоступний")
            self._detail.set("Не вдалося прочитати актуальний знімок.")
            self._cost.set("")
            self._progress.configure(value=0,maximum=1)
            self.canvas.delete("all")
            return
        signature=(snapshot,theme.current_mode())
        if signature==self._signature:
            return
        self._signature=signature
        label="Перевірено" if snapshot.source=="mixed" else "Завершено в черзі"
        self._summary.set(f"{label}: {snapshot.done} / {snapshot.total}   ·   Активні: {snapshot.active}   ·   Помилки: {snapshot.failed}"
                          if snapshot.total is not None else "Кількість завдань недоступна")
        self._progress.configure(maximum=max(1,snapshot.total or 0),value=snapshot.done)
        detail=SESSION_STATES.get(snapshot.state,"Останній зафіксований стан")
        if snapshot.source=="mixed":
            detail="TESTNET · "+detail+" · Знімок сесії, не доказ доставки або оплати."
        if snapshot.truncated:
            detail+=" Показано перші 128 завдань."
        self._detail.set(detail)
        if snapshot.quote_micro is not None and snapshot.remaining_micro is not None:
            self._cost.set(f"Ліміт оцінок: {snapshot.quote_micro/1e6:.6f} CHPOK використано в кошторисі · залишок {snapshot.remaining_micro/1e6:.6f} · не списання")
        else:
            self._cost.set("")
        self._draw(snapshot.nodes)

    def _draw(self,nodes):
        c=self.canvas
        c.configure(bg=theme.BG_CARD)
        c.delete("all")
        if not nodes:
            c.create_text(24,28,anchor="nw",text="Завдання з'являться після планування.",
                          fill=theme.FG_DIM)
            c.configure(scrollregion=(0,0,640,280))
            return
        # Mixed rows are topological. Local queue order need not be, so
        # forward dependencies use the existing positions without recursion.
        depths={}
        lanes={}
        positions={}
        for node in nodes:
            depth=min(15,max((depths.get(d,-1)+1 for d in node.dependencies),default=0))
            depths[node.number]=depth
            lane=lanes.get(depth,0)
            lanes[depth]=lane+1
            positions[node.number]=(24+depth*220,24+lane*84)
        for node in nodes:
            x,y=positions[node.number]
            for dep in node.dependencies:
                if dep in positions:
                    px,py=positions[dep]
                    c.create_line(px+192,py+28,x,y+28,fill=theme.BORDER,
                                  width=1,arrow="last")
        for node in nodes:
            x,y=positions[node.number]
            color=(theme.SUCCESS if node.state in ("done","verified") else
                   theme.ERROR if node.state=="failed" else
                   theme.WARN if node.state=="paused" else
                   theme.ACCENT if node.state in ("running","analyzing","checking","assigned") else theme.FG_DIM)
            c.create_rectangle(x,y,x+192,y+64,fill=theme.BG_ELEVATED,
                               outline=color,width=2)
            c.create_text(x+10,y+10,anchor="nw",fill=theme.FG,
                          text=f"{node.number:02d} · {LABELS[node.kind]}",width=174)
            c.create_text(x+10,y+38,anchor="nw",fill=color,
                          text=STATES[node.state],width=174)
        c.configure(scrollregion=(0,0,max(x for x,y in positions.values())+216,
                                   max(y for x,y in positions.values())+88))
