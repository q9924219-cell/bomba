MX SUITE    /    Windows x64    /    MX Simulator build 2026-05-14-1684

Open mx-suite.exe. MX Tuner, Lean assist and Grip and power share one window. The active release needs no other executable. Leave the old standalone helpers closed. Both features start off every time you open MX Suite.

Record with Ctrl+Shift+R or the Record screen. Stop both helpers before recording, including when waiting. Neither helper can start during a recording. Both can be armed together. Home leaves them running. Ctrl+Shift+L stops Lean assist only.

OFFLINE PRACTICE
Start either feature before or during practice. The app waits for a confirmed offline race with local control. After a restart it checks the game build, session, bike and track again before resuming with your latest choices. Never join online play with changes active. Turn both off first and wait for restoration. Loading or losing the session can make restoration impossible.

LEAN ASSIST
Observe logs the Normal calculation without corrections. Light, Normal, Strong and Custom require the active build. Each race starts with fresh air, landing and motion checks. The FC450 (2017) can start immediately. On any other bike take some grounded turns to complete a read-only check. It requires at least 384 consecutive-tick pairs with enough turning motion. A pass lasts only in memory for the same game process, bike and model. A failed check makes no corrections. Change bikes or stop and start again to retry.

                 Strength     Window (s)     Limit (degrees/s)
Light               0.80          0.25           40
Normal              1.00          0.40           70
Strong              1.25          0.60          110

Lean assist changes only chassis angular velocity. The air, landing and fallen checks override corrections. The maximum change is 65 degrees/s per tick. Corrections pause after eight minutes until a new race or restart. Settings live in lean-assist.txt. The logs folder gets one CSV per detected race after a valid sample. Action is the applied correction and Proposed is the request.

GRIP AND POWER
Choose Stock through +100% in 1% steps and select Turn on. Levels apply independently and are saved to grip-power.txt beside the app. Missing or invalid levels default to +10% each. Moving both to Stock turns the feature off. Grip changes positive friction coefficients on the track's used surfaces. Power changes positive full-throttle torque values. At +100%, the positive curve values double. This does not guarantee twice the speed or cornering force. These tables are shared by surface and bike model.

Turn off or close MX Suite to restore original values. A hidden copy of this same executable monitors the session, input connection and five-second heartbeat. It verifies restoration before capturing a new baseline. A temporary process-specific safety marker prevents reusing an unverified baseline. If the restart warning appears, close the game and restart it before riding again. Do not force-close the worker.

The default build is read-only and shows Grip and power as unavailable. Use the active release for both controls.


BUILD
Use Rust for Windows x64 with the MSVC or GNU linker. In the folder containing Cargo.toml run

cargo fmt --check
cargo test
cargo test --features active
cargo build --release --bin mx-suite
cargo build --release --features active --bin mx-suite

Both build commands target the same executable. Copy the first elsewhere before building the second if you want both. Set MX_CAPTURE to an existing folder to run the demonstration screenshots without starting the game reader. The audit and turns tools operate on recorded files. tests/controller-golden.txt contains the original controller outputs for the synthetic sequence in tests/controller.rs.
