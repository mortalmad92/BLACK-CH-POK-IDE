"""SR-09: compare real Python selection with the shared native scheduler.

Only normalized, scoped, in-memory selection; no model-generated source,
dispatch, persistence or tool execution. Intentional Rust recovery/scope
fences are covered separately by autonomous_policy native tests.
"""
import itertools
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from blackchpok_ide import queue_engine as py


RUST_HARNESS = r'''
use std::io::{self, BufRead};
use autonomous_policy::{next_ready, QueueGate, QueueTask, TaskStatus};
fn main() {
    let mut count = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let x: Vec<usize> = line.split_ascii_whitespace().map(|s| s.parse().unwrap()).collect();
        assert_eq!(x.len(), 10);
        let status = [TaskStatus::Done, TaskStatus::Failed, TaskStatus::Paused, TaskStatus::Cancelled][x[0]];
        let a_deps: &[&str] = match x[5] { 0=>&[], 1=>&["d"], 2=>&["missing"], _=>&["a"] };
        let b_deps: &[&str] = match x[6] { 0=>&[], 1=>&["d"], 2=>&["missing"], _=>&["b"] };
        let tasks = [
            QueueTask{id:"d",chat_id:if x[2]==0{"chat"}else{"other"},status,from_user:false,recovery_required:x[1]!=0,dependencies:&[]},
            QueueTask{id:"a",chat_id:"chat",status:TaskStatus::Pending,from_user:x[3]!=0,recovery_required:false,dependencies:a_deps},
            QueueTask{id:"b",chat_id:if x[8]==0{"chat"}else{"other"},status:TaskStatus::Pending,from_user:x[4]!=0,recovery_required:false,dependencies:b_deps},
        ];
        let gate = QueueGate{paused:x[7]==1,running:x[7]==2,storage_fault:x[7]==3,recovery_blocked:false};
        let actual = next_ready(&tasks,"chat",gate).unwrap().map_or(0,|i|i+1);
        assert_eq!(actual,x[9],"Python/Rust scoped selection mismatch: {line}");
        count += 1;
    }
    println!("{count}");
}
'''


def reference_rows():
    statuses = (py.DONE, py.FAILED, py.PAUSED, py.CANCELLED)
    for values in itertools.product(range(4), range(2), range(2), range(2),
                                    range(2), range(4), range(4), range(4), range(2)):
        state, recovery, scope, a_user, b_user, a_dep, b_dep, gate, b_scope = values
        queue = py.TaskQueue.__new__(py.TaskQueue)
        queue._hot_sync_disk = lambda: 0
        queue.paused = gate == 1
        queue.running_id = "fixture-active" if gate == 2 else ""
        queue._storage_fault = gate == 3
        queue.tasks = [
            py.QueueTask(text="dependency", id="d", chat_id="other" if scope else "chat",
                         status=statuses[state], recovery_required=bool(recovery)),
            py.QueueTask(text="first", id="a", chat_id="chat",
                         origin=py.ORIGIN_USER if a_user else py.ORIGIN_AGENT,
                         depends_on=[[], ["d"], ["missing"], ["a"]][a_dep]),
            py.QueueTask(text="second", id="b", chat_id="other" if b_scope else "chat",
                         origin=py.ORIGIN_USER if b_user else py.ORIGIN_AGENT,
                         depends_on=[[], ["d"], ["missing"], ["b"]][b_dep]),
        ]
        selected = queue.next_pending(chat_id="chat")
        expected = 0 if selected is None else queue.tasks.index(selected) + 1
        yield " ".join(map(str, (*values, expected)))


class NativeQueueSelectionParity(unittest.TestCase):
    def test_reference_fixture_count_and_distribution(self):
        rows = list(reference_rows())
        self.assertEqual(len(rows), 8192)
        self.assertEqual(len(set(rows)), len(rows))
        self.assertEqual({int(row.split()[-1]) for row in rows}, {0, 2, 3})

    @unittest.skipUnless(shutil.which("rustc"), "Rust toolchain unavailable")
    def test_actual_rust_selection_against_python(self):
        module = Path(__file__).resolve().parents[1] / "rust" / "autonomous_policy.rs"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / "queue_selection.rs"
            exe = root / ("queue_selection.exe" if os.name == "nt" else "queue_selection")
            src.write_text("#[path = " + json.dumps(str(module), ensure_ascii=False)
                           + "]\nmod autonomous_policy;\n" + RUST_HARNESS, encoding="utf-8")
            subprocess.run(["rustc", "--edition=2021", "-O", "--crate-name",
                            "queue_selection_parity", str(src), "-o", str(exe)],
                           check=True, capture_output=True, text=True, timeout=60)
            rows = list(reference_rows())
            result = subprocess.run([str(exe)], input="\n".join(rows) + "\n",
                                    capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.strip(), str(len(rows)))


if __name__ == "__main__":
    unittest.main()
