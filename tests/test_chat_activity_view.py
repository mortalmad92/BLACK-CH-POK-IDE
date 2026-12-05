"""Deferred regression tests for the read-only chat activity projection."""
import unittest
from dataclasses import asdict
from blackchpok_ide.chat_activity_view import project_activity, MAX_RECORDS, MAX_MARKS


class ChatActivityViewTests(unittest.TestCase):
    def test_empty(self):
        view=project_activity([])
        self.assertEqual(view.retained,0)
        self.assertEqual(view.marks,())

    def test_tool_outcomes_are_not_project_acceptance(self):
        rows=[{"name":"read_file","ok":True},
              {"name":"python_check","ok":False},
              {"name":"web_screenshot","ok":None}]
        view=project_activity(rows)
        self.assertEqual((view.succeeded,view.failed,view.pending),(1,1,1))
        self.assertEqual(tuple((m.category,m.state) for m in view.marks),
                         (("read","success"),("check","failed"),("vision","pending")))

    def test_bound_and_order(self):
        rows=[{"name":"read_file","ok":True} for _ in range(MAX_RECORDS+5)]
        rows[-1]={"name":"write_file","ok":False}
        view=project_activity(rows)
        self.assertEqual(view.retained,MAX_RECORDS)
        self.assertEqual(len(view.marks),MAX_MARKS)
        self.assertEqual(view.succeeded,MAX_RECORDS-1)
        self.assertEqual(view.marks[-1].number,MAX_RECORDS)
        self.assertEqual(view.marks[-1].category,"code")

    def test_raw_data_never_enters_projection(self):
        secret="SYNTHETIC_PRIVATE_FIXTURE"
        row={"name":secret,"ok":None,"arguments":secret,"id":secret,
             "command":secret,"result":secret,"path":secret}
        view=project_activity([row])
        self.assertEqual(view.marks[0].category,"other")
        self.assertNotIn(secret,repr(asdict(view)))
        self.assertEqual(row["path"],secret)

    def test_invalid_outcome_is_not_success(self):
        with self.assertRaises(ValueError):
            project_activity([{"name":"run_command","ok":1}])
        with self.assertRaises(ValueError):
            project_activity([None])


if __name__=="__main__":
    unittest.main()
