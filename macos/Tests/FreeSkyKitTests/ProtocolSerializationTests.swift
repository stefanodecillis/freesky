import XCTest
@testable import FreeSkyKit

final class ProtocolSerializationTests: XCTestCase {
    func testLiteralContractCommandsMatchRustSerde() throws {
        // Mirrors crates/freesky-api/tests/contract.rs
        let instruct = Command.instruct(text: "hi")
        XCTAssertEqual(
            try decodeJSON(Command.self, #"{"type":"instruct","text":"hi"}"#),
            instruct
        )
        XCTAssertEqual(try canonicalJSON(instruct), try canonicalJSONString(#"{"type":"instruct","text":"hi"}"#))

        let stop = Command.stop
        XCTAssertEqual(try decodeJSON(Command.self, #"{"type":"stop"}"#), stop)
        XCTAssertEqual(FreeSkyJSON.encodeString(stop), #"{"type":"stop"}"#)

        let setKeyNil = Command.setKey(provider: "openai", key: nil)
        XCTAssertEqual(
            try canonicalJSON(setKeyNil),
            try canonicalJSONString(#"{"type":"set_key","provider":"openai","key":null}"#)
        )
        XCTAssertEqual(
            try decodeJSON(Command.self, #"{"type":"set_key","provider":"openai","key":null}"#),
            setKeyNil
        )

        let allCommands: [Command] = [
            .activate,
            .deactivate,
            .instruct(text: "open Finder"),
            .stop,
            .pause,
            .resume,
            .answer(id: 7, approve: true),
            .setMicrophone(on: true),
            .setConfig(config: Config()),
            .setKey(provider: "anthropic", key: "sk-test"),
            .setKey(provider: "anthropic", key: nil),
            .testProvider(provider: "openai", model: "gpt-6.1-terra"),
            .setOwnWindows(rects: [Rect(x: 100, y: 20, w: 420, h: 140)]),
            .dismissOverlay(id: 42),
            .touched(at: Point(x: 10, y: 20.5), scrolled: true),
            .connect(to: .service("anthropic", key: "sk-1")),
            .connect(to: .service("chatgpt", key: nil)),
            .connect(to: .server(address: "my-server:8080", key: nil)),
            .cancelConnect,
            .disconnect(provider: "anthropic"),
            .listModels(provider: "anthropic"),
            .listenOnDevice,
            .removeOnDevice,
            .requestPermission(permission: .screenCapture),
            .saveMemory(id: nil, text: "Uses Helium"),
            .saveMemory(id: 7, text: "Uses Helium"),
            .saveMemory(id: nil, text: "Uses Helium", learned: true),
            .removeMemory(id: 7),
            .resetMemory,
            .testTelemetry(signal: .logs, endpoint: "http://localhost:4318/v1/logs"),
            .setTelemetryToken(token: "X-Team: 7"),
            .setTelemetryToken(token: nil),
            .watchDiagnostics(on: true),
            .watchDiagnostics(on: false),
        ]
        for command in allCommands {
            let encoded = try FreeSkyJSON.encode(command)
            let decoded = try FreeSkyJSON.decode(Command.self, from: encoded)
            XCTAssertEqual(decoded, command)
        }
    }

    func testLiteralContractEventsAndActionsMatchRustSerde() throws {
        // Mirrors crates/freesky-api/tests/contract.rs
        let stateEvent = try decodeJSON(Event.self, #"{"type":"state","state":"human_control"}"#)
        XCTAssertEqual(stateEvent, .state(state: .humanControl))
        XCTAssertEqual(
            try canonicalJSON(stateEvent),
            try canonicalJSONString(#"{"type":"state","state":"human_control"}"#)
        )

        let json = #"{"type":"memory","entries":[{"id":3,"text":"Uses Helium","learned":true}],"refused":null}"#
        let memory = try decodeJSON(Event.self, json)
        XCTAssertEqual(memory, .memory(entries: [MemoryEntry(id: 3, text: "Uses Helium", learned: true)]))
        XCTAssertEqual(try canonicalJSON(memory), try canonicalJSONString(json))
        XCTAssertEqual(
            try canonicalJSON(Command.saveMemory(id: nil, text: "Uses Helium")),
            try canonicalJSONString(#"{"type":"save_memory","id":null,"text":"Uses Helium"}"#)
        )

        // Omitted defaulted fields `button` and `modifiers` on Action::Click.
        let click = try decodeJSON(Action.self, #"{"type":"click","at":{"x":1,"y":2},"count":1}"#)
        XCTAssertEqual(click, .click(at: Point(x: 1, y: 2), button: .left, count: 1, modifiers: []))
        XCTAssertTrue(click.isInput)

        let highlight = Action.highlight(bounds: Rect(x: 10, y: 20, w: 30, h: 40), label: "Send")
        XCTAssertFalse(highlight.isInput)

        let allEvents: [Event] = [
            .state(state: .awaitingConfirmation),
            .message(id: 1, speaker: .agent, text: "Opening Safari", done: false),
            .actionStarted(id: 2, action: click, summary: "clicking button"),
            .actionFinished(id: 2, outcome: .done),
            .actionFinished(id: 3, outcome: .failed(message: "timed out")),
            .actionFinished(id: 4, outcome: .cancelled),
            .actionFinished(id: 5, outcome: .refused(message: "blocked by policy")),
            .overlays(items: [
                OverlayItem(id: 1, shape: .highlight(bounds: Rect(x: 1, y: 2, w: 3, h: 4), label: "Target")),
                OverlayItem(id: 2, shape: .arrow(from: Point(x: 0, y: 0), to: Point(x: 50, y: 50), label: nil)),
                OverlayItem(id: 3, shape: .note(at: Point(x: 20, y: 30), text: "Check here")),
            ]),
            .agentCursor(at: Point(x: 500, y: 300)),
            .confirmationNeeded(id: 9, message: "Delete draft", risk: .delete),
            .confirmationClosed(id: 9),
            .capturing(screen: true, microphone: false),
            .microphoneLevel(level: 0.5),
            .hearing(hearing: .understanding),
            .taskFinished(summary: "Done", usage: Usage(inputTokens: 100, cachedInputTokens: 40, outputTokens: 20)),
            .question(text: "Which one?"),
            .taskFinished(summary: "Done", note: "One is missing", answer: "- One\n- Two", usage: Usage()),
            .permission(permission: .accessibility, status: .granted),
            .capabilities(capabilities: Capabilities(
                desktop: "macOS 15.0",
                detectsTakeover: true,
                globalEscape: true,
                hidesOwnWindows: true,
                excludesApps: true,
                overlays: true
            )),
            .configChanged(config: Config()),
            .keyStatus(provider: "openai", present: true),
            .providerTested(provider: "openai", model: "gpt-6.1-terra", error: nil, latencyMs: 118),
            .transcribed(speechMs: 3400, characters: 12, tookMs: 900),
            .sessionForgotten,
            .stayAwake(on: true),
            .memory(entries: [MemoryEntry(id: 1, text: "Name: Ada")]),
            .memory(entries: [], refused: "The memory is full: 40 entries. Remove one first."),
            .telemetryOverruled(usage: nil, receivers: [.traces: "", .logs: "http://localhost:4318/v1/logs"]),
            .telemetryOverruled(usage: .off, receivers: [:], token: true),
            .telemetryTested(signal: .metrics, endpoint: "http://x", error: "Nobody answers at this address."),
            .telemetryToken(error: nil),
            .telemetryToken(error: "It could not be stored."),
            .diagnostics(report: Diagnostics()),
            .problem(message: "Key rejected", hint: "Update your API key in Settings."),
        ]
        for event in allEvents {
            let data = try FreeSkyJSON.encode(event)
            let roundTripped = try FreeSkyJSON.decode(Event.self, from: data)
            XCTAssertEqual(roundTripped, event)
        }
    }

    func testTheCoreHearsThatClicksAreNoticedHere() throws {
        // Mirrors crates/freesky-api/tests/contract.rs
        let old = #"{"desktop":"macOS 27.0","detects_takeover":true,"global_escape":true,"hides_own_windows":true,"#
            + #""excludes_apps":true,"overlays":true}"#
        XCTAssertFalse(try decodeJSON(Capabilities.self, old).noticesClicks)
        let new = old.replacingOccurrences(of: "}", with: #","notices_clicks":true}"#)
        XCTAssertTrue(try decodeJSON(Capabilities.self, new).noticesClicks)
        // Without it, the model is told to have the owner say when they are done.
        XCTAssertTrue(FreeSkyJSON.encodeString(Capabilities.currentMacOS()).contains(#""notices_clicks":true"#))
    }

    func testListeningOnThisMacMatchesRustSerde() throws {
        // Mirrors crates/freesky-api/tests/contract.rs
        for (setup, state) in [
            (OnDeviceSetup.unsupported, #"{"state":"unsupported"}"#),
            (.absent(bytes: 279), #"{"state":"absent","bytes":279}"#),
            (
                .downloading(done: 85, bytes: 279, waiting: true),
                #"{"state":"downloading","done":85,"bytes":279,"waiting":true}"#
            ),
            (.ready(bytes: 279), #"{"state":"ready","bytes":279}"#),
        ] + zip(SetupFault.allCases, ["no_room", "disk", "damaged", "gone"]).map({ why, name in
            (.failed(why: why, needed: 400, bytes: 279), #"{"state":"failed","why":"\#(name)","needed":400,"bytes":279}"#)
        }) {
            let json = #"{"type":"on_device","setup":\#(state)}"#
            XCTAssertEqual(try decodeJSON(Event.self, json), .onDevice(setup: setup))
            XCTAssertEqual(try canonicalJSON(Event.onDevice(setup: setup)), try canonicalJSONString(json))
        }
        XCTAssertThrowsError(try decodeJSON(OnDeviceSetup.self, #"{"state":"asleep"}"#))
        XCTAssertEqual(try decodeJSON(Event.self, #"{"type":"on_device_needed"}"#), .onDeviceNeeded)
        XCTAssertEqual(FreeSkyJSON.encodeString(Event.onDeviceNeeded), #"{"type":"on_device_needed"}"#)
        for (command, json) in [
            (Command.listenOnDevice, #"{"type":"listen_on_device"}"#),
            (.removeOnDevice, #"{"type":"remove_on_device"}"#),
        ] {
            XCTAssertEqual(try decodeJSON(Command.self, json), command)
            XCTAssertEqual(FreeSkyJSON.encodeString(command), json)
        }

        let chosen = #"{"provider":"on_device","model":"granite-speech-5.0","coordinates":null}"#
        XCTAssertEqual(try canonicalJSON(ModelRef.onDevice), try canonicalJSONString(chosen))
        XCTAssertTrue(ModelRef(provider: "on_device", model: "another").isOnDevice)
        XCTAssertFalse(ModelRef(provider: "openai", model: "granite-speech-5.0").isOnDevice)
    }

    func testLiteralTelemetryMatchesRustSerde() throws {
        // Mirrors crates/freesky-api/tests/contract.rs
        func check<T: Codable & Equatable>(_ value: T, _ json: String, line: UInt = #line) throws {
            XCTAssertEqual(try decodeJSON(T.self, json), value, line: line)
            XCTAssertEqual(try canonicalJSON(value), try canonicalJSONString(json), line: line)
        }
        try check(
            Telemetry(),
            #"{"usage":"minimal","keep":true,"receivers":{"traces":"","metrics":"","logs":""},"has_token":false}"#
        )
        XCTAssertTrue(try decodeJSON(Telemetry.self, #"{"has_token":true}"#).hasToken)
        XCTAssertEqual(
            try decodeJSON(Telemetry.self, #"{"receivers":{"logs":"x"}}"#), Telemetry(receivers: Receivers(logs: "x"))
        )
        try check(
            Event.telemetryOverruled(usage: .off, receivers: [.logs: "http://x/v1/logs"], token: true),
            #"{"type":"telemetry_overruled","usage":"off","receivers":{"logs":"http://x/v1/logs"},"token":true}"#
        )
        XCTAssertEqual(
            try decodeJSON(Event.self, #"{"type":"telemetry_overruled","usage":null,"receivers":{}}"#),
            .telemetryOverruled(usage: nil, receivers: [:], token: false)
        )
        try check(Command.setTelemetryToken(token: "x"), #"{"type":"set_telemetry_token","token":"x"}"#)
        try check(Command.setTelemetryToken(token: nil), #"{"type":"set_telemetry_token","token":null}"#)
        try check(Event.telemetryToken(error: nil), #"{"type":"telemetry_token","error":null}"#)
        try check(
            Event.telemetryTested(signal: .traces, endpoint: "x", error: nil),
            #"{"type":"telemetry_tested","signal":"traces","endpoint":"x","error":null}"#
        )
        try check(Command.watchDiagnostics(on: true), #"{"type":"watch_diagnostics","on":true}"#)
        try check(
            Command.testTelemetry(signal: .metrics, endpoint: "x"),
            #"{"type":"test_telemetry","signal":"metrics","endpoint":"x"}"#
        )
        let report = Diagnostics(
            processes: [ProcessUse(who: .windowServer, now: 0.5, memory: 7)],
            minutes: [Minute(freesky: 0.25)],
            timings: [Timing(what: .model, count: 3, failed: 1, averageMs: 900, longestMs: 1200)],
            incidents: [Incident(kind: .fault, part: .speech, fault: .rateLimited, count: 2, minutesAgo: 5)]
        )
        try check(
            Event.diagnostics(report: report),
            #"{"type":"diagnostics","report":{"processes":[{"who":"window_server","now":0.5,"average":null,"peak":null,"#
                + #""memory":7}],"minutes":[{"freesky":0.25,"window_server":null}],"timings":[{"what":"model","count":3,"#
                + #""failed":1,"average_ms":900,"longest_ms":1200}],"incidents":[{"kind":"fault","held":null,"#
                + #""part":"speech","fault":"rate_limited","last_action":null,"count":2,"minutes_ago":5}]}}"#
        )
    }

    func testAKeyOrATokenIsInNoLogLineAndNoDescription() {
        for command in [
            Command.setTelemetryToken(token: "secret"), .setKey(provider: "openai", key: "secret"),
            .connect(to: .service("openai", key: "secret")), .connect(to: .server(address: "my-server", key: "secret")),
        ] {
            let texts = [command.logLine ?? "", "\(command)", String(reflecting: command), "\([command])", "\(Optional(command) as Any)"]
            for text in texts {
                XCTAssertFalse(text.isEmpty || text.contains("secret"), text)
            }
        }
        XCTAssertNotEqual(Command.setTelemetryToken(token: "x").logLine, Command.setTelemetryToken(token: nil).logLine)
    }

    /// The names in `crates/freesky-api/src/telemetry.rs`. One that is missing here takes the whole report away.
    func testTheClosedListsOfTheMeasurementsAreThoseOfRust() throws {
        func names<List: RawRepresentable & CaseIterable>(_: List.Type) -> Set<String> where List.RawValue == String {
            Set(List.allCases.map(\.rawValue))
        }
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let source = try String(contentsOf: root.appending(path: "crates/freesky-api/src/telemetry.rs"), encoding: .utf8)
        func inRust(_ list: String) throws -> Set<String> {
            let start = try XCTUnwrap(source.range(of: "\n    \(list) {"), "\(list) is not there")
            let end = try XCTUnwrap(source.range(of: "\n    }", range: start.upperBound..<source.endIndex))
            let entries = source[start.upperBound..<end.lowerBound].matches(of: /= "([a-z_]+)",/)
            return Set(entries.map { String($0.1) })
        }
        XCTAssertEqual(names(Signal.self), try inRust("Signal"))
        XCTAssertEqual(names(Who.self), try inRust("Who"))
        XCTAssertEqual(names(Timed.self), try inRust("Timed"))
        XCTAssertEqual(names(IncidentKind.self), try inRust("IncidentKind"))
        XCTAssertEqual(names(Held.self), try inRust("Held"))
        XCTAssertEqual(names(Part.self), try inRust("Part"))
        XCTAssertEqual(names(Fault.self), try inRust("Fault"))
        XCTAssertEqual(names(ActionKind.self), try inRust("ActionKind"))
    }

    func testLiteralHostRequestsAndRepliesMatchHostRs() throws {
        // Mirrors crates/freesky-ffi/tests/host.rs
        XCTAssertEqual(try decodeJSON(HostRequest.self, #"{"type":"displays"}"#), .displays)
        XCTAssertEqual(
            try decodeJSON(HostRequest.self, #"{"type":"window_at","at":{"x":5.0,"y":6.0}}"#),
            .windowAt(at: Point(x: 5, y: 6))
        )
        XCTAssertEqual(
            try decodeJSON(HostRequest.self, #"{"type":"get_secret","name":"openai"}"#),
            .getSecret(name: "openai")
        )
        XCTAssertEqual(
            try decodeJSON(InputEvent.self, #"{"type":"text","grapheme":"è"}"#),
            .text(grapheme: "è")
        )

        let display = DisplayInfo(
            id: 1,
            name: "Built-in",
            bounds: Rect(x: 0, y: 0, w: 1512, h: 982),
            scale: 2,
            primary: true
        )
        XCTAssertEqual(
            try canonicalJSONString(HostReplyPayload.ok([display]).json),
            try canonicalJSONString(
                #"{"ok":[{"id":1,"name":"Built-in","bounds":{"x":0,"y":0,"w":1512,"h":982},"scale":2,"primary":true}]}"#
            )
        )
        XCTAssertEqual(HostReplyPayload.okNull.json, #"{"ok":null}"#)
        let nilSecret: String? = nil
        XCTAssertEqual(HostReplyPayload.okOptional(nilSecret).json, #"{"ok":null}"#)

        let deniedReply = HostReplyPayload.error(.permissionDenied(permission: .microphone))
        XCTAssertEqual(
            try canonicalJSONString(deniedReply.json),
            try canonicalJSONString(#"{"error":{"kind":"permission_denied","permission":"microphone"}}"#)
        )

        let allRequests: [HostRequest] = [
            .permission(permission: .screenCapture),
            .requestPermission(permission: .microphone),
            .displays,
            .startCapture(options: CaptureOptions(maxFps: 30, excludedApps: ["com.1password.1password"])),
            .stopCapture,
            .activeWindow,
            .windowAt(at: Point(x: 5, y: 6)),
            .elementAt(at: Point(x: 12, y: 34)),
            .focusedElement,
            .elements(limit: 50),
            .inSight(limit: 400),
            .openApp(name: "Finder"),
            .defaultBrowser,
            .held,
            .startInput(rate: 24_000),
            .stopInput,
            .stopPlayback,
            .getSecret(name: "openai"),
            .setSecret(name: "openai", value: "secret"),
            .deleteSecret(name: "openai"),
        ]
        for request in allRequests {
            let encoded = try FreeSkyJSON.encode(request)
            let decoded = try FreeSkyJSON.decode(HostRequest.self, from: encoded)
            XCTAssertEqual(decoded, request)
        }

        // Text-first host contract: `in_sight`, `WindowInSight`, and `Element.state` omission.
        XCTAssertEqual(try decodeJSON(HostRequest.self, #"{"type":"in_sight","limit":400}"#), .inSight(limit: 400))
        XCTAssertEqual(HostRequestLane.lane(for: .inSight(limit: 400)), .concurrent)

        let plainElement = Element(role: "button", name: "Save", bounds: Rect(x: 1, y: 2, w: 30, h: 20), focused: false, enabled: true)
        let plainJSON = FreeSkyJSON.encodeString(plainElement)
        XCTAssertFalse(plainJSON.contains("\"state\""), "nil state must be omitted to match skip_serializing_if")
        XCTAssertEqual(try decodeJSON(Element.self, plainJSON), plainElement)

        let stateful = Element(
            role: "text_field",
            name: "City",
            bounds: Rect(x: 10, y: 20, w: 120, h: 24),
            focused: true,
            enabled: true,
            state: "\"Bern\""
        )
        let inSightReply = WindowInSight(
            window: WindowInfo(appId: "com.apple.Safari", appName: "Safari", title: "Docs", bounds: Rect(x: 0, y: 25, w: 1200, h: 800)),
            elements: [stateful]
        )
        let encodedInSight = HostReplyPayload.ok([inSightReply]).json
        XCTAssertTrue(encodedInSight.contains(#""state":"\"Bern\"""#), encodedInSight)
        struct OkInSight: Decodable { let ok: [WindowInSight] }
        XCTAssertEqual(try decodeJSON(OkInSight.self, encodedInSight).ok, [inSightReply])
    }

    func testConfigDefaultsAndPartialDecoding() throws {
        // Empty JSON decodes to default Config just like #[serde(default)] in config.rs.
        let empty = try decodeJSON(Config.self, "{}")
        XCTAssertEqual(empty, Config())
        XCTAssertEqual(empty.general.shortcut, "ctrl+space")
        // Nobody who has not chosen it gets it, not even with the setting of an earlier version.
        XCTAssertFalse(empty.memory.enabled)
        XCTAssertFalse(empty.lab.insideApps)
        XCTAssertFalse(empty.lab.textFirst)
        XCTAssertTrue(try decodeJSON(Config.self, #"{"lab":{"text_first":true}}"#).lab.textFirst)
        XCTAssertFalse(try decodeJSON(Config.self, #"{"lab":{"inside_apps":true}}"#).lab.textFirst)
        XCTAssertFalse(try decodeJSON(Config.self, #"{"privacy":{"remember":true}}"#).memory.enabled)
        XCTAssertTrue(try decodeJSON(Config.self, #"{"memory":{"enabled":true}}"#).memory.enabled)
        XCTAssertEqual(empty.general.muteShortcut, "alt+shift+space")
        let mute = try decodeJSON(Config.self, #"{"general":{"mute_shortcut":"ctrl+alt+m"}}"#)
        XCTAssertEqual(mute.general.muteShortcut, "ctrl+alt+m")
        XCTAssertTrue(FreeSkyJSON.encodeString(mute).contains(#""mute_shortcut":"ctrl+alt+m""#))
        XCTAssertEqual(empty.general.workingAnimation, .cloud)
        let eye = try decodeJSON(Config.self, #"{"general":{"working_animation":"eye"}}"#)
        XCTAssertEqual(eye.general.workingAnimation, .eye)
        XCTAssertTrue(FreeSkyJSON.encodeString(eye).contains(#""working_animation":"eye""#))
        XCTAssertEqual(empty.control.resumeAfterSecs, 3)
        XCTAssertFalse(empty.control.keepFocus)

        // Partial section keeps other defaults.
        let partial = try decodeJSON(Config.self, #"{"control":{"max_turns":5}}"#)
        XCTAssertEqual(partial.control.maxTurns, 5)
        XCTAssertFalse(partial.control.keepFocus)
        XCTAssertFalse(partial.control.longTasks)
        XCTAssertTrue(try decodeJSON(Config.self, #"{"control":{"long_tasks":true}}"#).control.longTasks)
        XCTAssertEqual(try canonicalJSON(Control(longTasks: true))["long_tasks"] as? Bool, true)
        XCTAssertEqual(partial.control.resumeAfterSecs, 3)

        // Both 0 and null for resume_after_secs mean "never resume automatically", and encoding writes 0.
        let manualZero = try decodeJSON(Config.self, #"{"control":{"resume_after_secs":0}}"#)
        XCTAssertNil(manualZero.control.resumeAfterSecs)
        let encodedZeroControl = try canonicalJSON(manualZero.control)
        XCTAssertEqual(encodedZeroControl["resume_after_secs"] as? Int, 0)

        let manualNull = try decodeJSON(Config.self, #"{"control":{"resume_after_secs":null}}"#)
        XCTAssertNil(manualNull.control.resumeAfterSecs)
        let encodedNullControl = try canonicalJSON(manualNull.control)
        XCTAssertEqual(encodedNullControl["resume_after_secs"] as? Int, 0)

        let normalizedInit = Control(resumeAfterSecs: 0)
        XCTAssertNil(normalizedInit.resumeAfterSecs)
        XCTAssertEqual(try canonicalJSON(normalizedInit)["resume_after_secs"] as? Int, 0)

        // CoordinateSpace::Normalized1000 serialises as "normalized1000".
        let ref = ModelRef(provider: "gemini", model: "gemini-3.5-flash-lite", coordinates: .normalized1000)
        XCTAssertEqual(
            try canonicalJSON(ref),
            try canonicalJSONString(#"{"provider":"gemini","model":"gemini-3.5-flash-lite","coordinates":"normalized1000"}"#)
        )

        // Provider omits key_env when nil, includes when set.
        let provider = Provider(id: "ollama", style: .openaiChat, baseUrl: "http://localhost:11434/v1", keyless: true)
        let providerJSON = FreeSkyJSON.encodeString(provider)
        XCTAssertFalse(providerJSON.contains("key_env"))
        XCTAssertEqual(try decodeJSON(Provider.self, providerJSON), provider)
    }

    func testRiskOrderingAndSafetyDefaults() {
        XCTAssertTrue(Risk.navigate < Risk.communicate && Risk.communicate < Risk.privileged)
        XCTAssertEqual(max(Risk.delete, Risk.observe), .delete)

        let safety = Safety()
        for risk in [Risk.communicate, .agree, .delete, .purchase, .security] {
            XCTAssertEqual(safety.decide(risk), .automatic)
        }
        for risk in [Risk.credential, .privileged] {
            XCTAssertEqual(safety.decide(risk), .deny)
        }
        XCTAssertEqual(safety.decide(.observe), .allow)
    }

    private func decodeJSON<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try FreeSkyJSON.decode(type, from: json)
    }

    private func canonicalJSON<T: Encodable>(_ value: T) throws -> NSDictionary {
        let data = try FreeSkyJSON.encode(value)
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? NSDictionary)
    }

    private func canonicalJSONString(_ json: String) throws -> NSDictionary {
        let data = try XCTUnwrap(json.data(using: .utf8))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? NSDictionary)
    }
}
