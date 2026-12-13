"""Read-only embedded Live Studio panel: actual queue and background session states.

No fake activity, model execution, DB access, thumbnail decoding or spending
on the Tk event thread. The graph uses bounded static layout and redraws only
on snapshot changes. Existing Task Center owns local task commands.
"""
from __future__ import annotations

import tkinter as tk
from tkinter import ttk
from . import theme, i18n
from .live_studio_state import code_snapshot, local_snapshot, mixed_snapshot

SESSION_STATES = frozenset(("no_chat","limit","unavailable","observed","paused",
    "blocked","error","canceled","mixed_claims_complete","network_wait",
    "stopped","terminal","waiting","rejected"))


class LiveStudio(tk.Frame):
    def __init__(self,master,*,queue,chat_id_provider,on_close):
        super().__init__(master,bg=theme.BG)
        self.queue=queue
        self.chat_id_provider=chat_id_provider
        self._session=None
        self._session_chat=""
        self._timer=None
        self._signature=None
        self._graph_scope=None
        self._source=tk.StringVar(value="local")
        self._labels={key:tk.StringVar(master=self,value=i18n.tr("studio."+key))
                      for key in ("title","close","chat","network")}
        self._summary=tk.StringVar()
        self._detail=tk.StringVar()
        self._cost=tk.StringVar()
        head=tk.Frame(self,bg=theme.BG)
        head.pack(fill="x",padx=20,pady=(18,6))
        tk.Label(head,textvariable=self._labels["title"],font=("TkDefaultFont",19,"bold"),
                 bg=theme.BG,fg=theme.FG).pack(side="left")
        ttk.Button(head,textvariable=self._labels["close"],command=on_close).pack(side="right")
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
        self._detail_label=tk.Label(self,textvariable=self._detail,bg=theme.BG,fg=theme.FG_DIM,
                 anchor="w",justify="left",wraplength=280)
        self._detail_label.pack(fill="x",padx=20,pady=4)
        self._cost_label=tk.Label(self,textvariable=self._cost,bg=theme.BG,fg=theme.FG_DIM,
                 anchor="w",justify="left",wraplength=280)
        self._cost_label.pack(fill="x",padx=20)
        self.bind("<Configure>",self._resize,add="+")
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
        self._language_root=self.winfo_toplevel()
        self._language_binding=self._language_root.bind(i18n.LANGUAGE_CHANGED,self._language_changed,add="+")

    def _resize(self,event):
        if event.widget is self:
            width=max(80,event.width-40)
            self._detail_label.configure(wraplength=width)
            self._cost_label.configure(wraplength=width)

    def _language_changed(self,event=None):
        for key,var in self._labels.items():
            var.set(i18n.tr("studio."+key))
        self._signature=None
        self.refresh()

    def attach_session(self,session,*,chat_id=""):
        """Explicit local host attachment; never start or stop a session here."""
        if session is not None:
            from .codemesh_session import MeshSession
            from .codemesh_coordinator import MeshCoordinator
            from .codemesh_mixed_coordinator import MixedCoordinator
            if not isinstance(session,MeshSession) or not isinstance(session.coordinator, (MeshCoordinator, MixedCoordinator)):
                raise ValueError("Expected existing CodeMesh session")
        if session is not None and (not isinstance(chat_id,str) or not chat_id):
            raise ValueError("CodeMesh session requires a chat owner")
        self._session=session
        self._session_chat=chat_id if session is not None else ""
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
                    self._language_root.unbind(i18n.LANGUAGE_CHANGED,self._language_binding)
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
        available=False
        try:
            owner=self.chat_id_provider()
            available=self._session is not None and bool(owner) and owner==self._session_chat
            self._remote.configure(state="normal" if available else "disabled")
            if not available:
                self._source.set("local")
            if self._source.get()=="mixed" and available:
                from .codemesh_coordinator import MeshCoordinator
                project = code_snapshot if isinstance(self._session.coordinator, MeshCoordinator) else mixed_snapshot
                snapshot=project(self._session.snapshot())
            else:
                snapshot=local_snapshot(self.queue,owner)
        except (ValueError,TypeError,AttributeError,KeyError,RuntimeError):
            self._graph_scope=None
            if not available:
                self._remote.configure(state="disabled")
                self._source.set("local")
            # An unavailable snapshot must clear stale evidence, but repeated
            # failures need not rebuild the identical graph every poll.
            signature=("projection_error",theme.current_mode(),i18n.get_lang())
            if signature==self._signature:
                return
            self._summary.set(i18n.tr("studio.error"))
            self._detail.set(i18n.tr("studio.error_detail"))
            self._cost.set("")
            self._progress.configure(value=0,maximum=1)
            self._draw((),empty_message=i18n.tr("studio.error_detail"))
            self._reset_viewport()
            self._signature=signature
            return
        scope=(owner,snapshot.source)
        signature=(scope,snapshot,theme.current_mode(),i18n.get_lang())
        if signature==self._signature:
            return
        self._signature=signature
        label=i18n.tr("studio.status.verified" if snapshot.source=="mixed" else "studio.status.done")
        self._summary.set(i18n.tr("studio.summary",label=label,done=snapshot.done,
            total=snapshot.total,active=snapshot.active,failed=snapshot.failed)
            if snapshot.total is not None else i18n.tr("studio.unknown_total"))
        self._progress.configure(maximum=max(1,snapshot.total or 0),value=snapshot.done)
        detail=i18n.tr("studio.session."+(snapshot.state if snapshot.state in SESSION_STATES else "default"))
        if snapshot.source=="code":
            if snapshot.total is not None:
                self._summary.set(i18n.tr("studio.code_counts", done=snapshot.done,
                    total=snapshot.total, leased=snapshot.active, rejected=snapshot.failed))
            if snapshot.state=="pieces_verified":
                detail=i18n.tr("studio.code_verified")
            if snapshot.state=="canceled":
                detail+=" "+i18n.tr("studio.remote_cancel_unknown")
            detail=i18n.tr("studio.testnet_detail",detail=detail)
        if snapshot.source=="mixed":
            if snapshot.state=="canceled":
                detail+=" "+(i18n.tr("studio.remote_cancel_unknown")
                    if snapshot.remote_cancel_unconfirmed is None else
                    i18n.tr("studio.remote_cancel_count",
                            count=snapshot.remote_cancel_unconfirmed))
            detail=i18n.tr("studio.testnet_detail",detail=detail)
        if snapshot.truncated:
            detail+=" "+i18n.tr("studio.truncated")
        self._detail.set(detail)
        if snapshot.quote_micro is not None and snapshot.remaining_micro is not None:
            self._cost.set(i18n.tr("studio.quote",quoted=snapshot.quote_micro/1e6,
                                   remaining=snapshot.remaining_micro/1e6))
        else:
            self._cost.set("")
        empty_message=detail if snapshot.total is None or snapshot.state=="no_chat" else None
        if snapshot.source=="code" and snapshot.total is not None:
            empty_message=i18n.tr("studio.code_aggregate")
        self._draw(snapshot.nodes,empty_message=empty_message)
        if scope!=self._graph_scope:
            self._reset_viewport()
        self._graph_scope=scope

    def _reset_viewport(self):
        self.canvas.xview_moveto(0)
        self.canvas.yview_moveto(0)

    def _draw(self,nodes,*,empty_message=None):
        c=self.canvas
        c.configure(bg=theme.BG_CARD)
        c.delete("all")
        if not nodes:
            c.create_text(24,28,anchor="nw",
                          text=empty_message if empty_message is not None else i18n.tr("studio.empty"),
                          fill=theme.FG_DIM,width=580)
            c.configure(scrollregion=(0,0,640,280))
            return
        # Mixed rows are topological. Local queue order need not be, so
        # forward dependencies use the existing positions without recursion.
        notes={}
        labels={}
        offsets={}
        card_height=64
        note_font=("TkDefaultFont",9)

        def text_height(text, **style):
            probe=c.create_text(0,0,anchor="nw",text=text,width=174,**style)
            bounds=c.bbox(probe)
            c.delete(probe)
            return bounds[3]-bounds[1] if bounds else 0

        for node in nodes:
            parts=[]
            if node.recovery_required:
                parts.append(i18n.tr("operations.recovery_required"))
            observed=node.operations
            if observed.status!="not_started" or node.recovery_required:
                key="operations.compact" if observed.status=="available" else "operations."+observed.status
                parts.append(i18n.tr(key,pending=observed.pending,
                    confirmed=observed.confirmed,uncertain=observed.uncertain))
            notes[node.number]="\n".join(parts)
            title=i18n.tr("studio.node",number=node.number,kind=i18n.tr("studio.kind."+node.kind))
            state=i18n.tr("studio.status."+node.state)
            labels[node.number]=(title,state)
            state_y=max(38,10+text_height(title)+4)
            note_y=state_y+text_height(state)+6
            offsets[node.number]=(state_y,note_y)
            if parts:
                # Size the existing cards from actual localized text metrics;
                # long translated labels must not overlap the next task.
                card_height=max(card_height,note_y+text_height(notes[node.number],font=note_font)+12)
            else:
                card_height=max(card_height,note_y+6)
        depths={}
        lanes={}
        positions={}
        for node in nodes:
            depth=min(15,max((depths.get(d,-1)+1 for d in node.dependencies),default=0))
            depths[node.number]=depth
            lane=lanes.get(depth,0)
            lanes[depth]=lane+1
            positions[node.number]=(24+depth*220,24+lane*(card_height+20))
        for node in nodes:
            x,y=positions[node.number]
            for dep in node.dependencies:
                if dep in positions:
                    px,py=positions[dep]
                    c.create_line(px+192,py+card_height/2,x,y+card_height/2,fill=theme.BORDER,
                                  width=1,arrow="last")
        for node in nodes:
            x,y=positions[node.number]
            color=(theme.WARN if node.recovery_required else
                   theme.SUCCESS if node.state in ("done","verified") else
                   theme.ERROR if node.state=="failed" else
                   theme.WARN if node.state in ("paused","interrupted") else
                   theme.ACCENT if node.state in ("running","analyzing","checking","assigned") else theme.FG_DIM)
            c.create_rectangle(x,y,x+192,y+card_height,fill=theme.BG_ELEVATED,
                               outline=color,width=2)
            c.create_text(x+10,y+10,anchor="nw",fill=theme.FG,
                          text=labels[node.number][0],width=174)
            c.create_text(x+10,y+offsets[node.number][0],anchor="nw",fill=color,
                          text=labels[node.number][1],width=174)
            if notes[node.number]:
                observed=node.operations
                warning=(node.recovery_required or observed.status=="unavailable"
                         or observed.pending or observed.uncertain)
                c.create_text(x+10,y+offsets[node.number][1],anchor="nw",width=174,font=note_font,
                              fill=theme.WARN if warning else theme.FG_DIM,
                              text=notes[node.number])
        c.configure(scrollregion=(0,0,max(x for x,y in positions.values())+216,
                                   max(y for x,y in positions.values())+card_height+24))
