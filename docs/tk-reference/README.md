# Python desktop reference · Windows

[Native chat and code cards](rust-chat-export-uk.png) use a synthetic three-role ChatStore export. In Chats, select the folder icon and choose a Markdown export inside the workspace. Drag the horizontal divider above the composer to resize it. Double-click to reset. The native viewer does not access protected chat storage or run inference.

[Full Windows frame 65c31d4](rust-window-uk.png) includes the bottom status strip and new native navigation. The earlier client-sized capture omitted the bottom of the frame.

Compare [Rust workspace e538e4f](rust-workspace-uk.png) and [Tk workspace](workspace.png) at 3440 × 1377. Drafts and their archive are session-only.

Source revision `34584f6f9ee539d537a138ee2f9d14dbaa4d27db`. Ukrainian dark theme. The workspace capture uses an isolated application profile. The main and dock sets record mapped controls only. Other views use the original Tk classes in a test host, with default settings, empty providers and sample palette entries. These are initial visible states. Hardware and library checks can still be in progress. Scrollable content extends beyond some images.

[Widget geometry](widgets.tsv) uses Tk client coordinates. Mapped means Tk mapped the widget, which can still be clipped. Rows repeat across views. The command flag records a Tk command option only. Event bindings can also implement actions. No field values are exported.

[Source inventory](controls.tsv) lists candidate widget construction, event binding, menu and window sites in first-party Python code. Runtime loops may generate multiple controls per site. Dynamic dispatch, canvas drawings, inherited widgets and OS dialogs require manual review. Neither inventory proves a click, a completed workflow or Rust acceptance. No private chat transcript is included.

| View | Pixels | Mapped widget rows | SHA-256 | Standalone Rust coverage |
|---|---:|---:|---|---|
| [dock-hub](dock-hub.png) | 1240 × 780 | 23 | `a4c3fb263003b5aeaca9ac5c28d8bf77059e40cb7a25af5cc9ac823cb6dc348c` | Pending parity |
| [dock-hub-0-1](dock-hub-0-1.png) | 1240 × 780 | 24 | `fbd3af5d9532848375bf7e65df1a811c42f7dfcdb2e2d909391bd6d623723bd5` | Pending parity |
| [dock-hub-0-2](dock-hub-0-2.png) | 1240 × 780 | 22 | `755d3730a5afb695e31c13bafbd74a563dc19b23342919eb1eefe24d0c3e186d` | Pending parity |
| [dock-search](dock-search.png) | 1000 × 650 | 9 | `345bf9676de66716c6d2a5debb8523a1a0b3188932392e240b7cc99892186414` | Partial |
| [dock-tasks](dock-tasks.png) | 1100 × 720 | 30 | `d866f71dae07b1d21938f44e864f7321387015df13391fbf2ea2ae81b513d516` | Pending parity |
| [dock-terminal](dock-terminal.png) | 1040 × 650 | 12 | `360f6ebe6d28f62912fc832e131bc9de982f197599a728f345cbcf17a3b36445` | Pending parity |
| [extra-search](extra-search.png) | 480 × 341 | 13 | `e060dddc753214b9336e5beff6480bb4087170d7132dc2ba623bc90a5ce2bf73` | Partial |
| [extra-show_commands](extra-show_commands.png) | 669 × 373 | 31 | `ecf03f15e8536028a9bc6c180627b162f5278ef987b95151501d38a58d966e7f` | Pending parity |
| [extra-show_efforts](extra-show_efforts.png) | 397 × 277 | 19 | `d9b1797f806d9fef03a5310ecbd1949ece98fd338128076b8a9f990a47489168` | Pending parity |
| [extra-show_models](extra-show_models.png) | 397 × 117 | 4 | `9be0ad06d1e5b4f83e74cd3219b66deed19e682cac2aadf5d43d2b37967d97e7` | Pending parity |
| [extra-show_permissions](extra-show_permissions.png) | 675 × 135 | 10 | `23f8b4875bd03b7bd018a678a622050b166aacbf1cab14624cd24fecab633e2d` | Pending parity |
| [extra-show_root](extra-show_root.png) | 397 × 117 | 7 | `8fc082aa392f425b0f1a1e0ba1703895067526ef7860d7dcad2b6deae4455d02` | Pending parity |
| [main-autonomous](main-autonomous.png) | 3440 × 1377 | 321 | `586f2157c6d7f125203876485db0a6014482f8721ba5785a6420cbe51f60a6c0` | Pending parity |
| [main-cases](main-cases.png) | 3440 × 1377 | 266 | `ef14fb58a2f558685637309b9ece1f2e9df4784bdc5b56705584eac74e88e811` | Pending parity |
| [main-changes](main-changes.png) | 3440 × 1377 | 305 | `32f52c1d064ed9444de7fb4ec96eff4de8bbad9f39c4dada459b6a91bafc48ad` | Pending parity |
| [main-chats](main-chats.png) | 3440 × 1377 | 248 | `b5386596fd78293d8b43768113d2e41274bf97b548bd8e01a0aeb8f3ea956e98` | Partial |
| [main-explorer](main-explorer.png) | 3440 × 1377 | 305 | `5d330518a956bb4b713b803fd301de651247e9670a343f5ddd838fd91cbfbd63` | Partial |
| [main-mcp](main-mcp.png) | 3440 × 1377 | 305 | `1daaf5f185ee47633f8fa8644c03fd61f2765c063e915e778a7b479744e126af` | Pending parity |
| [main-neuromesh](main-neuromesh.png) | 3440 × 1377 | 307 | `e3ea7501a9905154b14ad9002dcc7eb9553c2c8318b18db9edc452fa599ed9c0` | Pending parity |
| [main-outline](main-outline.png) | 3440 × 1377 | 307 | `6997464a484fc7c1c15023b5d3df0a8dc816e29b3fc6213033d4e13da4191ec9` | Pending parity |
| [main-queue](main-queue.png) | 3440 × 1377 | 305 | `82c3a67c3380d50edadc2560607ac11ee9c5a397594be63a29399d4e2b5da74f` | Pending parity |
| [main-rag](main-rag.png) | 3440 × 1377 | 309 | `30b6462020e156d90ce3a2cf7326ae9456aa5206ad3d3a673ee20e3172a2e229` | Pending parity |
| [main-runtime](main-runtime.png) | 3440 × 1377 | 311 | `2def386673a3491554a5222cbc8b80df30872f31cc4ad39e391e3a2cd4827aab` | Pending parity |
| [main-skills](main-skills.png) | 3440 × 1377 | 309 | `32dd2cc0d77a5b3d9a045015d65ac218759a2496c21a060e047e5760bb2aec96` | Pending parity |
| [main-tools](main-tools.png) | 3440 × 1377 | 559 | `acf2249d7eebc6d950b608f672ae895d898f4b09127997e7f3933627f863243e` | Pending parity |
| [menu-ChatModeMenu](menu-ChatModeMenu.png) | 206 × 229 | 12 | `d908c45eb2caa6768e648dc1a88e6bfde4f12acca975779cac7fb4c039d6b9a4` | Pending parity |
| [menu-ModeMenu](menu-ModeMenu.png) | 387 × 445 | 22 | `a268a30c1d3c42662467252f9d40c441868c0a0c68de5fb5f0241cc80c604b70` | Pending parity |
| [menu-ModelSelector](menu-ModelSelector.png) | 380 × 377 | 7 | `3409bdb21a5cb4a8e3b31857fae60603e0f656108eb9f00f297dca60e694b7ee` | Pending parity |
| [menu-WorkspaceMenu](menu-WorkspaceMenu.png) | 236 × 134 | 6 | `b7bc532690e1c004aaf66672ca66d652c7972ff6eb3390eeb91c6fa44c0ae093` | Pending parity |
| [palette](palette.png) | 640 × 460 | 11 | `55e474602d1b62a7d1c1f33df0b85874f8f1787f5bfb7b3b3626d57ea309f012` | Partial |
| [panel-ChangesPanel](panel-ChangesPanel.png) | 920 × 650 | 8 | `975c1a6a23d7e0510176792b7cd4c8813d57ae0513c6ec74c0471bbb9e665efc` | Pending parity |
| [panel-ChatListPanel](panel-ChatListPanel.png) | 920 × 650 | 9 | `06ad8f48eb20b886bc3f426efbd8743d3b371faf3087dbbf6b2d76baae316ee8` | Partial |
| [panel-CodeEditor](panel-CodeEditor.png) | 920 × 650 | 3 | `9d5a7b3b840650fb59f6c5d9235174be85daa0b8103327b014587bd6fd0e50ab` | Partial |
| [panel-ContextPanel](panel-ContextPanel.png) | 920 × 650 | 26 | `991b06ffbd7525a51cd885191fec79258cf92b96336157bacd84037a38da553d` | Pending parity |
| [panel-NeuromeshPanel](panel-NeuromeshPanel.png) | 920 × 650 | 13 | `72c008fe18e5df4fe9eda469f9df5622432fb7a768a245951415f9945a75f626` | Pending parity |
| [panel-OutlinePanel](panel-OutlinePanel.png) | 920 × 650 | 7 | `f1b31943dd9913a0acae57921cc34d001a84fc49917c3e3f15ec0a9af982ddb5` | Pending parity |
| [panel-PreviewPanel](panel-PreviewPanel.png) | 920 × 650 | 17 | `4e03b87a01510982362b000c7290bd58278cc4af98e205002179d9dc124ea472` | Pending parity |
| [panel-ProjectSearch](panel-ProjectSearch.png) | 920 × 650 | 9 | `9bbd8b2ae3abfdd682472c8db5ed0ae259c8578a0a15af83f2cd91c9328c2878` | Partial |
| [panel-RuntimePanel](panel-RuntimePanel.png) | 920 × 650 | 15 | `e480745dfd20b065f82a56a8df08e75d0fc6c350aad55f9e12d4b09493e34c64` | Pending parity |
| [settings-0 Model](settings-0.png) | 1060 × 660 | 252 | `69584d7476371365dcbac4352fbb908687ee18c995089d651d4c0165a8bcae83` | Pending parity |
| [settings-1 AI Runtime](settings-1.png) | 1060 × 660 | 221 | `a1f403d4e39d54c41ff7ea8ad6bd3fa4efaaa6445dd4f9720930ba90d84ce2e3` | Pending parity |
| [settings-2 Editor](settings-2.png) | 1060 × 660 | 201 | `eb8eeb382d64a763185dd3fe33b926ff4693198cb0ce0b318ee41431f191c342` | Partial |
| [settings-3 Agent](settings-3.png) | 1060 × 660 | 176 | `ae7402c4ef38f7d9b945c23cc450efdab202e6b6d04ba669e0334e90b5e727d8` | Pending parity |
| [settings-4 Sections](settings-4.png) | 1060 × 660 | 136 | `121e847d7765f8cb4ed4967310fab86525899392c02ab2b5e9ac662b660a14ab` | Pending parity |
| [settings-5 MCP](settings-5.png) | 1060 × 660 | 106 | `85e00637579c411876a0f93bec35e2d9f95e4853be3a97e58611b054470971bd` | Pending parity |
| [settings-6 Cloud agents](settings-6.png) | 1060 × 660 | 100 | `03c04b3b1c1cf9dba2e8cedb493d0206381cbbb83a1fd6c7743c4032c41c4828` | Pending parity |
| [settings-7 Social](settings-7.png) | 1060 × 660 | 76 | `aa2d7ca0d041f5a30a6ade1dd0b7db7caf1b98b9571eb84218337c37ec51cebd` | Pending parity |
| [settings-8 Voice](settings-8.png) | 1060 × 660 | 39 | `c7094967039b936ede81f87ffdc2055a86a69218a3e11c384d16a4a79829dcfc` | Pending parity |
| [wizard-hardware](wizard-hardware.png) | 680 × 620 | 31 | `6b26d40d49c9f4362f4b8ae751a8c05c525692102504d06f6bd519343afcff66` | Pending parity |
| [wizard-libs](wizard-libs.png) | 680 × 620 | 20 | `603187b8694b18ae7448db728f6db398d298bbc177b261b9bd739632da85dc77` | Pending parity |
| [wizard-model](wizard-model.png) | 680 × 620 | 71 | `2c0e2a12acf3fbb0827d919b28415ffde291e0f2999352664e003feb188cccfe` | Pending parity |
| [wizard-region](wizard-region.png) | 680 × 620 | 22 | `51f7fc7f3f39842c5ed2941bb61211e8994c78b47330023075dc2890af2c2780` | Pending parity |
| [wizard-tools](wizard-tools.png) | 680 × 620 | 20 | `674b45f24927a654fb6f92a960e0fab05fa4ac19e5532eb3828484c0c680ef5a` | Pending parity |
| [workspace](workspace.png) | 3440 × 1377 | unmeasured | `ec626a3d98e27e0b83da9a3eb7ee8565c32fe720b8c4c1fdbe6aaa8a4535906a` | Partial |

Partial means related working controls exist, with visual and functional differences still open. Chats hold session drafts and explicitly selected, read-only Markdown exports. Project search and file replacement do not implement every Tk option. The native palette only indexes integrated actions. Editor preferences cover theme, font size, line numbers and current-line highlighting. Ctrl+, opens Settings. Custom layout saves as BCSESSION3. The reader accepts BCSESSION1 and BCSESSION2. Older readers cannot restore BCSESSION3.

Still to inspect: transient menus and dialogs, scroll positions, account and permission states, nested tabs, validation failures, languages and themes. Record separate visual and action evidence before accepting a control.
