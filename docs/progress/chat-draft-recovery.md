# Chat draft recovery, 31 December

At 85aaf5edb, damaging the first of two PNGs left an empty attachment list after save. The loader now warns and keeps reading. The second PNG survives reopening and saving.

The Bots test sends text and two images to a missing journal, then enters new text before processing the failure. On the original code the images joined the new text. Switching away before polling also replaced the new text. Both paths now keep the new draft intact. When the composer is occupied, the desk worker writes the failed text and relative PNG paths under `store/unsent/` and reports the file path. Recovery from that file is manual. An empty composer still gets the failed draft back directly.

On Linux, 16 agent bar and focus tests passed, 4 interactive or release tests were skipped, and all 11 source checks passed. The workspace check passed for all targets. The regression runs inside `conversations_keep_separate_agent_sessions_drafts_and_image_history`. It uses a temporary store and simulated input.

Reviewed `target/drafts/{editor,desk-member}-{1440x900,960x640}-{light,dark}.png` from the Linux build. Grade B for the standard chat scenes. Both composers remain visible. The narrow crew view shortens some task descriptions. The screenshots show the editor with the PIC programmer demo and a Bots conversation. The tests cover the recovery notice and files. The notice was not visually graded. Windows and macOS were not run.

On macOS I blocked the recovery directory, sent a message, entered a second draft and switched away. The worker now warns once and retries with the original text and image IDs while Kelvin stays open. When I removed the obstruction, it saved the failed message and kept the new draft. Quitting makes one last attempt. A disk that stays unavailable can still prevent recovery.
