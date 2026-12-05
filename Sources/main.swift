import AppKit

if Array(CommandLine.arguments.dropFirst()) == ["--check-bundle"] {
    let checks: [String: Bool]? = readSnapshot(["--check-bundle"])
    exit(checks?["reader"] == true && checks?["pricing"] == true ? 0 : 1)
}

let controller = Controller()
NSApplication.shared.delegate = controller
NSApplication.shared.run()
