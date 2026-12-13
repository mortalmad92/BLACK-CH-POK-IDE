# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: IDE-08 protect narrow viewport drawing and avoid late events after widget destruction.
"""Compact action trace inside the existing chat activity dock.

No independent polling, background worker, window or animation timer.
The owning chat batches redraws with its existing event loop.
"""
from __future__ import annotations

import tkinter as tk
from . import i18n, theme
from .chat_activity_view import ActivityView

GLYPHS={"read":"◇","code":"{}","run":"▶","check":"✓","vision":"⊙",
        "network":"⇄","other":"•"}
OUTCOMES={"success":"✓","failed":"!","pending":"…"}
COLORS={"success":"SUCCESS","failed":"ERROR","pending":"FG_DIM"}


class ActivityRibbon(tk.Frame):
    def __init__(self,master):
        super().__init__(master,bg=theme.BG_CARD,bd=0)
        self._view=None
        self._signature=None
        self._closed=False
        self._summary=tk.StringVar(master=self)
        self._latest=tk.StringVar(master=self)
        self._outcomes=tk.StringVar(master=self)
        self.columnconfigure(0,weight=1)
        # Grid supplies the actual width. A content-sized label otherwise
        # requests its wrap width plus padding, resizing the canvas again.
        self.summary=tk.Label(self,width=1,textvariable=self._summary,bg=theme.BG_CARD,
            fg=theme.FG_BRIGHT,font=theme.font(9,"bold"),anchor="w",justify="left")
        self.summary.grid(row=0,column=0,sticky="ew",padx=6)
        self.canvas=tk.Canvas(self,height=34,bg=theme.BG_CARD,highlightthickness=0,
                              bd=0,takefocus=False)
        self.canvas.grid(row=1,column=0,sticky="ew",padx=6,pady=2)
        self.latest=tk.Label(self,width=1,textvariable=self._latest,bg=theme.BG_CARD,
            fg=theme.FG_DIM,font=theme.font(8),anchor="w",justify="left")
        self.latest.grid(row=2,column=0,sticky="ew",padx=6,pady=(0,3))
        self.outcomes=tk.Label(self,width=1,textvariable=self._outcomes,bg=theme.BG_CARD,
            fg=theme.FG_DIM,font=theme.font(8),anchor="w",justify="left")
        self.outcomes.grid(row=3,column=0,sticky="ew",padx=6,pady=(0,3))
        self.canvas.bind("<Configure>",self._resize,add="+")
        self.bind("<Map>",self._mapped,add="+")
        self.bind("<Destroy>",self._destroyed,add="+")
        # Never shadow tkinter.Misc._root(), used by widget lookup and events.
        self._language_root=self.winfo_toplevel()
        self._lang_binding=self._language_root.bind(i18n.LANGUAGE_CHANGED,self._language_changed,add="+")

    def show_view(self,view):
        if not isinstance(view,ActivityView):
            raise ValueError("Expected local activity projection")
        self._view=view
        if not view.retained:
            self.grid_remove()
            self._signature=None
            self._summary.set("")
            self._latest.set("")
            self._outcomes.set("")
            self.canvas.delete("all")
            return
        self.grid()
        self._paint()

    def _mapped(self,event):
        if event.widget is self:
            self._paint()

    def _resize(self,event):
        width=max(40,event.width)
        self.summary.configure(wraplength=width)
        self.latest.configure(wraplength=width)
        self.outcomes.configure(wraplength=width)
        self._paint()

    def _language_changed(self,event=None):
        self._signature=None
        self._paint()

    def _destroyed(self,event):
        if event.widget is not self:
            return
        self._closed=True
        if self._lang_binding:
            try:
                self._language_root.unbind(i18n.LANGUAGE_CHANGED,self._lang_binding)
            except tk.TclError:
                pass
            finally:
                self._lang_binding=None

    def _paint(self):
        view=self._view
        if self._closed or view is None or not view.retained or not view.marks or not self.winfo_viewable():
            return
        width=max(1,self.canvas.winfo_width())
        signature=(view,width,i18n.get_lang(),theme.current_mode())
        if signature==self._signature:
            return
        self.configure(bg=theme.BG_CARD)
        self.summary.configure(bg=theme.BG_CARD,fg=theme.FG_BRIGHT)
        self.latest.configure(bg=theme.BG_CARD,fg=theme.FG_DIM)
        self.outcomes.configure(bg=theme.BG_CARD,fg=theme.FG_DIM)
        o=view.outcomes
        parts=[]
        if o.changed_files:
            parts.append(i18n.tr("activity.files_count",count=o.changed_files))
        if o.captures_reported:
            parts.append(i18n.tr("activity.capture_count",count=o.captures_reported))
        if o.checks_succeeded or o.checks_failed:
            parts.append(i18n.tr("activity.check_count",ok=o.checks_succeeded,failed=o.checks_failed))
        if o.commands_succeeded or o.commands_failed:
            parts.append(i18n.tr("activity.command_count",ok=o.commands_succeeded,failed=o.commands_failed))
        if o.source_passed or o.source_failed or o.source_unavailable or o.source_not_checked:
            parts.append(i18n.tr("activity.source_checks",ok=o.source_passed,
                failed=o.source_failed,unavailable=o.source_unavailable,unchecked=o.source_not_checked))
        self._outcomes.set(" · ".join(parts))
        if parts:
            self.outcomes.grid()
        else:
            self.outcomes.grid_remove()
        self._summary.set(i18n.tr("activity.summary",total=view.retained,
            success=view.succeeded,failed=view.failed,pending=view.pending))
        last=view.marks[-1]
        self._latest.set(i18n.tr("activity.latest",
            kind=i18n.tr("activity.kind."+last.category),
            state=i18n.tr("activity.state."+last.state)))
        c=self.canvas
        c.delete("all")
        c.configure(bg=theme.BG_CARD)
        count=min(len(view.marks),max(1,(width-8)//32))
        marks=view.marks[-count:]
        spacing=min(42,max(1,(width-8)//count))
        xs=[width//2] if count==1 else [4+spacing//2+i*spacing for i in range(count)]
        if count>1:
            c.create_line(xs[0],14,xs[-1],14,fill=theme.BORDER_SOFT,width=2)
        for x,mark in zip(xs,marks):
            color=getattr(theme,COLORS[mark.state])
            c.create_oval(x-11,3,x+11,25,fill=theme.BG_ELEVATED,outline=color,width=2)
            c.create_text(x,14,text=GLYPHS[mark.category],fill=theme.FG,
                          font=theme.font(8,"bold"))
            c.create_text(x,30,text=OUTCOMES[mark.state],fill=color,font=theme.font(8))
        self._signature=signature
