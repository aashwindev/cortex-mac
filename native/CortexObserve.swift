import AppKit
import CoreGraphics
import Foundation
import ScreenCaptureKit
import Vision

struct Observation: Encodable {
    let capturedAt: String
    let app: String?
    let bundleId: String?
    let windowTitle: String?
    let text: String?
    let screenPermission: Bool
    let error: String?
}

@main
enum CortexObserve {
    static func main() async {
        let wantsOCR = CommandLine.arguments.contains("--ocr")
        let app = NSWorkspace.shared.frontmostApplication
        let base = (
            appName: app?.localizedName,
            bundleId: app?.bundleIdentifier
        )

        guard wantsOCR else {
            emit(Observation(
                capturedAt: ISO8601DateFormatter().string(from: Date()),
                app: base.appName,
                bundleId: base.bundleId,
                windowTitle: nil,
                text: nil,
                screenPermission: CGPreflightScreenCaptureAccess(),
                error: nil
            ))
            return
        }

        guard CGPreflightScreenCaptureAccess() else {
            _ = CGRequestScreenCaptureAccess()
            emit(Observation(
                capturedAt: ISO8601DateFormatter().string(from: Date()),
                app: base.appName,
                bundleId: base.bundleId,
                windowTitle: nil,
                text: nil,
                screenPermission: false,
                error: "Grant Screen Recording access in System Settings → Privacy & Security"
            ))
            return
        }

        do {
            guard let processId = app?.processIdentifier else {
                throw ObserverError.noForegroundApplication
            }
            let content = try await SCShareableContent.excludingDesktopWindows(
                true,
                onScreenWindowsOnly: true
            )
            let windows = content.windows.filter { window in
                window.owningApplication?.processID == processId
                    && window.isOnScreen
                    && window.windowLayer == 0
                    && window.frame.width >= 80
                    && window.frame.height >= 80
            }
            guard let window = windows.max(by: {
                $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height
            }) else {
                throw ObserverError.noForegroundWindow
            }

            let configuration = SCStreamConfiguration()
            let scale = NSScreen.main?.backingScaleFactor ?? 2
            configuration.width = min(Int(window.frame.width * scale), 3_840)
            configuration.height = min(Int(window.frame.height * scale), 2_160)
            configuration.showsCursor = false
            configuration.capturesAudio = false
            let filter = SCContentFilter(desktopIndependentWindow: window)
            let image = try await SCScreenshotManager.captureImage(
                contentFilter: filter,
                configuration: configuration
            )
            let text = try recognizeText(in: image)
            emit(Observation(
                capturedAt: ISO8601DateFormatter().string(from: Date()),
                app: base.appName,
                bundleId: base.bundleId,
                windowTitle: window.title,
                text: text.isEmpty ? nil : String(text.prefix(12_000)),
                screenPermission: true,
                error: nil
            ))
        } catch {
            emit(Observation(
                capturedAt: ISO8601DateFormatter().string(from: Date()),
                app: base.appName,
                bundleId: base.bundleId,
                windowTitle: nil,
                text: nil,
                screenPermission: true,
                error: error.localizedDescription
            ))
        }
    }

    private static func recognizeText(in image: CGImage) throws -> String {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .fast
        request.usesLanguageCorrection = false
        request.minimumTextHeight = 0.012
        let handler = VNImageRequestHandler(cgImage: image, orientation: .up)
        try handler.perform([request])
        return (request.results ?? [])
            .compactMap { $0.topCandidates(1).first?.string }
            .joined(separator: "\n")
    }

    private static func emit(_ observation: Observation) {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        do {
            FileHandle.standardOutput.write(try encoder.encode(observation))
            FileHandle.standardOutput.write(Data([0x0A]))
        } catch {
            FileHandle.standardError.write(Data("Could not encode observation\n".utf8))
            Foundation.exit(1)
        }
    }
}

enum ObserverError: LocalizedError {
    case noForegroundApplication
    case noForegroundWindow

    var errorDescription: String? {
        switch self {
        case .noForegroundApplication:
            "No foreground application is available"
        case .noForegroundWindow:
            "The foreground application has no capturable window"
        }
    }
}
