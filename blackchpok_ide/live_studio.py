"""Read-only Live Studio window: actual queue and background session states.

No fake activity, model execution, DB access, thumbnail decoding or spending
on the Tk event thread. The graph uses bounded static layout and redraws only
on snapshot changes. Existing Task Center owns local task commands.
"""
from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from . import theme, i18n
from .live_studio_state import local_snapshot, mixed_snapshot

SESSION_STATES = frozenset(("no_chat","limit","unavailable","observed","paused",
    "blocked","error","canceled","mixed_claims_complete","network_wait",
    "stopped","terminal","waiting"))


class LiveStudio(tk.Frame):
    def __init__(self,master,*,queue,chat_id_provider,open_tasks):
        super().__init__(master,bg=theme.BG)
        self.queue=queue
        self.chat_id_provider=chat_id_provider
        self._session=None
        self._timer=None
        self._signature=None
        self._source=tk.StringVar(value="local")
        self._labels={key:tk.StringVar(master=self,value=i18n.tr("studio."+key))
                      for key in ("title","tasks","chat","network")}
        self._summary=tk.StringVar()
        self._detail=tk.StringVar()
        self._cost=tk.StringVar()
        head=tk.Frame(self,bg=theme.BG)
        head.pack(fill="x",padx=20,pady=(18,6))
        tk.Label(head,textvariable=self._labels["title"],font=("TkDefaultFont",19,"bold"),
                 bg=theme.BG,fg=theme.FG).pack(side="left")
        ttk.Button(head,textvariable=self._labels["tasks"],command=open_tasks).pack(side="right")
        modes=tk.Frame(self,bg=theme.BG)
        modes.pack(fill="x",padx=20,pady=4)
        ttk.Radiobutton(modes,textvariable=self._labels["chat"],variable=self._source,
                        value="local",command=self.refresh).pack(side="left")
        self._remote=ttk.Radiobutton(modes,textvariable=self._labels["network"],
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
        self._language_binding=master.bind(i18n.LANGUAGE_CHANGED,self._language_changed,add="+")

    def _language_changed(self,event=None):
        for key,var in self._labels.items():
            var.set(i18n.tr("studio."+key))
        self._signature=None
        self.refresh()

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
            if self._language_binding:
                try:
                    self.master.unbind(i18n.LANGUAGE_CHANGED,self._language_binding)
                except tk.TclError:
                    pass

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
            self._summary.set(i18n.tr("studio.error"))
            self._detail.set(i18n.tr("studio.error_detail"))
            self._cost.set("")
            self._progress.configure(value=0,maximum=1)
            self.canvas.delete("all")
            return
        signature=(snapshot,theme.current_mode(),i18n.get_lang())
        if signature==self._signature:
            return
        self._signature=signature
        label=i18n.tr("studio.status.verified" if snapshot.source=="mixed" else "studio.status.done")
        self._summary.set(i18n.tr("studio.summary",label=label,done=snapshot.done,
            total=snapshot.total,active=snapshot.active,failed=snapshot.failed)
            if snapshot.total is not None else i18n.tr("studio.unknown_total"))
        self._progress.configure(maximum=max(1,snapshot.total or 0),value=snapshot.done)
        detail=i18n.tr("studio.session."+(snapshot.state if snapshot.state in SESSION_STATES else "default"))
        if snapshot.source=="mixed":
            detail=i18n.tr("studio.testnet_detail",detail=detail)
        if snapshot.truncated:
            detail+=" "+i18n.tr("studio.truncated")
        self._detail.set(detail)
        if snapshot.quote_micro is not None and snapshot.remaining_micro is not None:
            self._cost.set(i18n.tr("studio.quote",quoted=snapshot.quote_micro/1e6,
                                   remaining=snapshot.remaining_micro/1e6))
        else:
            self._cost.set("")
        self._draw(snapshot.nodes)

    def _draw(self,nodes):
        c=self.canvas
        c.configure(bg=theme.BG_CARD)
        c.delete("all")
        if not nodes:
            c.create_text(24,28,anchor="nw",text=i18n.tr("studio.empty"),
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
                          text=i18n.tr("studio.node",number=node.number,kind=i18n.tr("studio.kind."+node.kind)),width=174)
            c.create_text(x+10,y+38,anchor="nw",fill=color,
                          text=i18n.tr("studio.status."+node.state),width=174)
        c.configure(scrollregion=(0,0,max(x for x,y in positions.values())+216,
                                   max(y for x,y in positions.values())+88))
