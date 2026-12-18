# CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
# Scope: Handle corrupt persisted dimensions without crashing and reject ambiguous pane spans.
"""Pure workspace geometry, independent of Tk and agent execution."""
from __future__ import annotations

# Preferred minimums, not hard widget constraints. Scale them down together
# when a narrow window cannot fit every explicitly visible pane.
_MINIMUM = {"chat": 260, "editor": 420, "context": 170, "preview": 380, "studio": 320}


def _width(value, default: int = 0) -> int:
    try:
        return max(0, int(value))
    except (TypeError, ValueError, OverflowError):
        return default


def pane_widths(total: int, panes: list[str], preferred: dict[str, int]) -> list[int]:
    """Allocate the complete horizontal span without starving the editor.

    Existing pane order and visibility are preserved. The editor is elastic;
    in chat-only mode the chat is elastic instead. On narrow screens all
    minimums shrink proportionally. No widget is destroyed or auto-hidden.
    """
    total = _width(total)
    if not panes:
        return []
    if len(panes) == 1:
        return [total]
    minima = [_MINIMUM.get(name, 120) for name in panes]
    minimum_sum = sum(minima)
    if total < minimum_sum:
        # Cumulative rounding preserves the exact total even for tiny widths.
        result = []
        previous = running = 0
        for minimum in minima:
            running += minimum
            end = total * running // minimum_sum
            result.append(end - previous)
            previous = end
        return result

    elastic = (panes.index("editor") if "editor" in panes else
               panes.index("chat") if "chat" in panes else len(panes) - 1)
    wanted = list(minima)
    for i, name in enumerate(panes):
        if i == elastic:
            continue
        target = _width(preferred.get(name), minima[i])
        if name == "chat" and "editor" in panes:
            # Preserve the user's size whenever there is room, but avoid a
            # previously maximized chat swallowing the editor on resize.
            share = 0.28 if "preview" in panes else 0.32 if "context" in panes else 0.46
            target = min(target, int(total * share))
        wanted[i] = max(minima[i], target)

    # Allocate the elastic pane first, then share surplus proportionally
    # among the requested expansions of other visible panes.
    reserve = minima[elastic]
    if "editor" in panes:
        share = 0.30 if "preview" in panes else 0.45
        reserve = max(reserve, min(int(total * share),
                                    total - minimum_sum + minima[elastic]))
    extra = total - minimum_sum - (reserve - minima[elastic])
    demands = [max(0, wanted[i] - minima[i]) for i in range(len(panes))]
    demand = sum(demands)
    if demand > extra:
        running = previous = 0
        result = list(minima)
        for i, requested in enumerate(demands):
            running += requested
            end = extra * running // demand
            result[i] += end - previous
            previous = end
    else:
        result = wanted
    result[elastic] += total - sum(result)
    return result


def pane_spans(total: int, panes: list[str], sashes: list[int]) -> dict[str, int]:
    """Convert sash coordinates into individual widths, not cumulative ones."""
    if total < 0 or not panes or len(set(panes)) != len(panes) or len(sashes) != len(panes) - 1:
        return {}
    edges = [0, *sashes, total]
    if any(a > b for a, b in zip(edges, edges[1:])):
        return {}
    return {name: b - a for name, a, b in zip(panes, edges, edges[1:])}


def migrate_shell_layout(saved) -> bool:
    """One-time, non-destructive migration of oversized legacy panel sizes.

    Keep unrelated layout values; future user adjustments are not reset.
    """
    if saved.is_visible("shell_v2_migrated", False):
        return False
    for key, default, maximum in (
        ("sidebar_width", 250, 300),
        ("context_width", 230, 280),
        ("bottom_height", 220, 280),
    ):
        saved.set(key, min(_width(saved.get(key, default), default) or default, maximum))
    for key, maximum in (("chat_split", 480), ("composer_height", 240)):
        value = _width(saved.get(key))
        if value > 0:
            saved.set(key, min(value, maximum))
    saved.set_visible("shell_v2_migrated", True)
    return True
