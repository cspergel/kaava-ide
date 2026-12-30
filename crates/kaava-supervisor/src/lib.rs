// A Team Builder team's approved subagent files ("Decided 2026-11-28").
pub mod agent_files;
pub mod agents;
pub mod backlog;
// Project binders (docs/plans/2026-11-27-project-binders.md).
pub mod binders;
// The Build Map's plan file (the controller plan, M1.5).
// Starting and stopping kaava-bridge.exe while Phone is on (the phone companion plan, Task 5).
pub mod bridge_host;
pub mod build_plan;
// The controller plan, M2.8: Kaava's own plans as a Build Map source.
pub mod kaava_plans;
pub mod mockups;
// Sessions grouped by goal (kaava-native docs/PLAN-next-stretch.md, Step 2).
pub mod missions;
pub mod mission_title;
pub mod mission_hub;
pub mod card_hub;
pub mod mission_store;
pub mod phone_log;
// Build and test facts from runs the tabs made (the Spy plan, Task 11).
pub mod checks;
pub mod compose;
// The Chief of Staff's readers (docs/plans/2026-11-28-chief-of-staff-teams.md).
pub mod cos;
pub mod conpty;
pub mod dir_watch;
pub mod dll_search;
pub use kaava_engine::{engine, vt};
pub mod environment;
pub mod git;
pub mod hook_hub;
pub mod hook_intake;
pub mod hook_scan;
pub mod hook_state;
pub mod instance;
// Push channels and the trigger feed (the phone companion plan, Part 1).
pub mod notify;
pub mod peek;
pub mod peer;
// Playbooks and their runs (the controller plan, M2.1-M2.3).
pub mod playbooks;
// Starting a session from the phone (the phone companion plan, "Decided 2026-11-27: start from phone").
pub mod phone_start;
// Pairing a phone and the paired devices (the phone companion plan, Task 6).
pub mod phone_pair;
pub mod phone_push;
pub mod photos;
// Kaava Remote: the phone sees and drives every tab (docs/design/phone-remote).
pub mod remote;
pub mod view;
pub mod desk;
pub mod duo;
// The planning files a project already has (planning presets for an existing project).
pub mod plan_survey;
pub mod plan_find;
// The Build Map's plan files watched (the controller plan, M1.5).
pub mod plan_watch;
pub mod programs;
// Launch profile templates (the adapters plan, Task B5).
pub mod profiles_templates;
// Shell profiles Kaava suggests: Windows Terminal's settings (read only) and the shells installed.
pub mod shell_cmds;
pub mod shell_profiles;
// Launch profiles at work (the adapters plan, Task B3).
pub mod profiles;
// A project's model and effort for its new Claude tabs (the adapters plan, "Decided 2026-11-27").
pub mod project_model;
// New project: the folder, its `git init` and its plans, made on the user's click (decided 2026-11-29).
pub mod project_new;
pub mod pty;
pub mod radar;
// The Remote Control link watcher (the phone companion plan, CP13).
pub mod remote_link;
pub mod repo;
pub mod review;
pub mod scrollback;
pub mod server;
pub mod session;
pub mod signals;
pub mod state;
// A task given to another agent in its own copy of the project (approved 2026-12-26).
pub mod task_copy;
pub mod timeline;
pub mod usage;
