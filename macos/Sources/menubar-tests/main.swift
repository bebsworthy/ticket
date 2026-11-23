import Foundation

// menubar-tests [FILTER]              the unit tests
// menubar-tests integration [TICKET]  a real launchd agent under a throwaway label
setvbuf(stdout, nil, _IOLBF, 0)
var arguments = Array(CommandLine.arguments.dropFirst())
let ok: Bool
// A process for the staleness test (a copy of this program).
if arguments.first == "hold" {
    sleep(30)
    exit(0)
}
if arguments.first == "integration" {
    ok = await runIntegration(ticket: arguments.dropFirst().first)
} else {
    let suites = machineTests + machineInvariantTests + decodingTests + launchdTests + fileTests
        + menuTests + configTests + clientTests + engineTests
    ok = await run(suites, only: arguments.first)
}
exit(ok ? 0 : 1)
