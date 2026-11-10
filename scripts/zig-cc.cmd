@echo off
set "taskZigArgs=%*"
set "taskZigArgs=%taskZigArgs:x86_64-pc-windows-gnu=x86_64-windows-gnu%"
"%~dp0..\.dev\zig\zig-windows-x86_64-0.13.0\zig.exe" cc -target x86_64-windows-gnu %taskZigArgs%
