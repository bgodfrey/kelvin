import AppKit

guard CommandLine.arguments.count == 2 else {
    fatalError("Usage: swift tools/release/mac-open.swift /path/to/Kelvin.app")
}
let bundle = URL(fileURLWithPath: CommandLine.arguments[1])
let files = FileManager.default
let scratch = files.temporaryDirectory.appendingPathComponent(UUID().uuidString)
let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    .appendingPathComponent("../assembly/example/main/main.kicad_pcb")
let board = scratch.appendingPathComponent(source.lastPathComponent)
let lock = scratch.appendingPathComponent("~main.kicad_pcb.lck")
try files.createDirectory(at: scratch, withIntermediateDirectories: false)
try files.copyItem(at: source, to: board)
try files.copyItem(at: source.deletingPathExtension().appendingPathExtension("kicad_pro"), to: scratch.appendingPathComponent("main.kicad_pro"))

let config = NSWorkspace.OpenConfiguration()
config.createsNewApplicationInstance = true
NSWorkspace.shared.open([board], withApplicationAt: bundle, configuration: config) { app, error in
    if let error { print(error) }
    var opened = false
    if let app {
        let deadline = Date().addingTimeInterval(30)
        while !app.isTerminated && Date() < deadline && !files.fileExists(atPath: lock.path) {
            RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        }
        opened = files.fileExists(atPath: lock.path)
        app.forceTerminate()
    }
    try! files.removeItem(at: scratch)
    if !opened { print("Kelvin did not lock the board on cold launch") }
    exit(opened ? 0 : 1)
}
RunLoop.main.run()
