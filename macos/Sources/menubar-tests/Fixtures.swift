/// Captured from a hermetic `ticket serve` and a throwaway launchd agent
/// (macOS 27, 2026-11-23); only paths were shortened.
enum Fixture {
    static let health = #"""
{"ok":true,"data":{"served":null,"versions":{"app":"0.1.0","md_fmt":18}}}
"""#

    static let notFound = #"""
{"ok":false,"error":{"code":"not-found","message":"no such API route: GET /api/nope — project routes live under /api/projects/{CODE}/","details":{"method":"GET","path":"/api/nope"}}}
"""#

    static let questions = #"""
{"ok":true,"data":{"projects":[{"doing":1,"error":null,"open":1,"shortcode":"AAA","to_decide":1},{"doing":0,"error":null,"open":0,"shortcode":"BBB","to_decide":0},{"doing":null,"error":{"code":"not-found","message":"project CCC is registered at /tmp/world/c, but /tmp/world/c/.ticket/config.toml is missing — restore the project files and re-run `ticket project register /tmp/world/c`, or `ticket project unregister CCC` to drop the stale entry"},"open":null,"shortcode":"CCC","to_decide":null}],"rows":[{"answer":null,"asked_by":"Ada Probe","blocking":false,"clarify":null,"context":"Context here.","date":"2026-11-23T11:50:44Z","decided":null,"default":null,"edited":null,"id":"q-vhwwrps","multiple":false,"project":"AAA","question":"Which cache should we use?","revised":null,"status":"open","suggestions":[{"approved":false,"detail":"fine","recommended":true,"text":"LRU"},{"approved":false,"detail":"meh","recommended":false,"text":"FIFO"}],"ticket":"AAA-zjn8","ticket_deleted":false,"ticket_excerpt":null,"ticket_status":"doing","ticket_theme":null,"ticket_title":"Pick a cache"},{"answer":null,"asked_by":"Ada Probe","blocking":false,"clarify":{"by":"Ada Probe","date":"2026-11-23T11:51:05Z","note":"say more"},"context":null,"date":"2026-11-23T11:50:44Z","decided":null,"default":null,"edited":null,"id":"q-pn70ktd","multiple":false,"project":"AAA","question":"Flagged: what did you mean?","revised":null,"status":"open","suggestions":[{"approved":false,"detail":"x","recommended":false,"text":"A"},{"approved":false,"detail":"y","recommended":false,"text":"B"}],"ticket":"AAA-zjn8","ticket_deleted":false,"ticket_excerpt":null,"ticket_status":"doing","ticket_theme":null,"ticket_title":"Pick a cache"}],"shown":2,"total":2}}
"""#

    static let events = """
event: hello
data: {"fallback":{"poll_ms":10000},"type":"hello"}


"""

    static let printRunning = """
gui/501/dev.ticket.menubar.test.p1 = {
	active count = 1
	path = /tmp/world/dev.ticket.menubar.test.p1.plist
	type = LaunchAgent
	state = running

	program = /Users/x/.cargo/bin/ticket
	arguments = {
		/Users/x/.cargo/bin/ticket
		serve
		--no-open
		--port
		17952
	}

	working directory = /

	stdout path = /tmp/world/l.log
	stderr path = /tmp/world/l.log
	inherited environment = {
		SSH_AUTH_SOCK => /var/run/com.apple.launchd.XXXX/Listeners
	}

	default environment = {
		PATH => /usr/bin:/bin:/usr/sbin:/sbin
	}

	environment = {
		OSLogRateLimit => 64
		TICKET_REGISTRY => /tmp/world/registry
		HOME => /tmp/world/home
		XPC_SERVICE_NAME => dev.ticket.menubar.test.p1
	}

	domain = gui/501 [100104]
	asid = 100104
	minimum runtime = 10
	exit timeout = 5
	runs = 1
	pid = 78271
	immediate reason = semaphore
	forks = 0
	execs = 1
	initialized = 1
	trampolined = 1
	started suspended = 0
	proxy started suspended = 0
	checked allocations = 0 (queried = 1)
	checked allocations reason = no host
	checked allocations flags = 0x0
	last exit code = (never exited)

	semaphores = {
		successful exit => 0
	}

	resource coalition = {
		ID = 186098
		type = resource
		state = active
		active count = 1
		name = dev.ticket.menubar.test.p1
	}

	jetsam coalition = {
		ID = 186099
		type = jetsam
		state = active
		active count = 1
		name = dev.ticket.menubar.test.p1
	}

	spawn type = interactive (4)
	jetsam priority = 40
	jetsam memory limit (active) = (unlimited)
	jetsam memory limit (inactive) = (unlimited)
	jetsamproperties category = daemon
	jetsam thread limit = 32
	cpumon = default
	resource limits = {
		maxfiles (soft) => 8192
	}

	sanitizer flags = 0x0

	properties = inferred program
}

"""

    /// After SIGKILL, waiting for launchd's restart.
    static let printKilled = """
gui/501/dev.ticket.menubar.test.p1 = {
	active count = 0
	path = /tmp/world/dev.ticket.menubar.test.p1.plist
	type = LaunchAgent
	state = spawn scheduled

	program = /Users/x/.cargo/bin/ticket
	arguments = {
		/Users/x/.cargo/bin/ticket
		serve
		--no-open
		--port
		17952
	}

	working directory = /

	stdout path = /tmp/world/l.log
	stderr path = /tmp/world/l.log
	inherited environment = {
		SSH_AUTH_SOCK => /var/run/com.apple.launchd.XXXX/Listeners
	}

	default environment = {
		PATH => /usr/bin:/bin:/usr/sbin:/sbin
	}

	environment = {
		OSLogRateLimit => 64
		TICKET_REGISTRY => /tmp/world/registry
		HOME => /tmp/world/home
		XPC_SERVICE_NAME => dev.ticket.menubar.test.p1
	}

	domain = gui/501 [100104]
	asid = 100104
	minimum runtime = 10
	exit timeout = 5
	runs = 1
	last terminating signal = Killed: 9

	semaphores = {
		successful exit => 0
	}

	resource coalition = {
		ID = 186098
		type = resource
		state = active
		active count = 1
		name = dev.ticket.menubar.test.p1
	}

	jetsam coalition = {
		ID = 186099
		type = jetsam
		state = active
		active count = 1
		name = dev.ticket.menubar.test.p1
	}

	spawn type = interactive (4)
	jetsam priority = 40
	jetsam memory limit (active) = (unlimited)
	jetsam memory limit (inactive) = (unlimited)
	jetsamproperties category = daemon
	jetsam thread limit = 32
	cpumon = default
	resource limits = {
		maxfiles (soft) => 8192
	}

	sanitizer flags = 0x0

	properties = inferred program
}

"""

    static let printMissing = """
Bad request.
Could not find service "dev.ticket.menubar.test.p1" in domain for user gui: 501

"""
}
