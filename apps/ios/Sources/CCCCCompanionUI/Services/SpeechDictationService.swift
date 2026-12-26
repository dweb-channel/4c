import CCCCCompanionCore
import Foundation
import Observation

#if os(iOS)
import AVFoundation
import Speech
#endif

/// 原生语音听写服务（用于快速语音回复 agent，不上传第三方录音文件）。
///
/// 并发安全架构：
/// 所有 `AVAudioSession`、`AVAudioEngine`、`installTap` 与 `SFSpeechRecognizer` 的底层操作与回调
/// 均封装在非主线程的 `SpeechAudioController` 中执行，彻底杜绝 Swift 6 在音频实时线程
/// 触发 `@MainActor` 隔离断言闪退（`dispatch_assert_queue_fail`），同时避免阻塞主线程。
@MainActor
@Observable
public final class SpeechDictationService {
    public private(set) var isRecording: Bool = false
    public private(set) var transcript: String = ""
    public private(set) var errorMessage: String?

    @ObservationIgnored private var isStarting: Bool = false

    #if os(iOS)
    @ObservationIgnored private let controller = SpeechAudioController()
    #endif

    public init() {}

    public func toggleRecording(onText: @escaping @MainActor (String) -> Void) async {
        if isRecording {
            stop()
        } else {
            await start(onText: onText)
        }
    }

    public func start(onText: @escaping @MainActor (String) -> Void) async {
        #if os(iOS)
        guard !isStarting else { return }
        isStarting = true
        defer { isStarting = false }

        stop()
        errorMessage = nil

        let speechStatus = await SpeechAudioController.requestSpeechAuthorization()
        guard speechStatus == .authorized else {
            errorMessage = L10n.t("speech.permission_required")
            return
        }

        let micAllowed = await SpeechAudioController.requestRecordPermission()
        guard micAllowed else {
            errorMessage = L10n.t("speech.mic_required")
            return
        }

        #if targetEnvironment(simulator)
        // iOS 模拟器在无宿主机麦克风授权时初始化 AURemoteIO 会触发系统层 _ReportRPCTimeout SIGABRT，
        // 无法被 Swift 捕获；模拟器上直接友好降级提示，真机走完整端侧录音听写。
        errorMessage = L10n.t("speech.unavailable")
        return
        #else
        let preferredLocale = CompanionLanguagePreference.current().locale
        do {
            try await controller.start(locale: preferredLocale) { [weak self] text, errorText, shouldStop in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    if let text, self.isRecording {
                        self.transcript = text
                        onText(text)
                    }
                    if let errorText, self.isRecording {
                        self.errorMessage = errorText
                    }
                    if shouldStop {
                        self.stop()
                    }
                }
            }
            isRecording = true
        } catch let err as SpeechControllerError {
            stop()
            switch err {
            case .recognizerUnavailable, .audioInputUnavailable:
                errorMessage = L10n.t("speech.unavailable")
            }
        } catch {
            stop()
            errorMessage = error.localizedDescription
        }
        #endif
        #else
        errorMessage = L10n.t("speech.ios_only")
        #endif
    }

    public func stop() {
        #if os(iOS)
        controller.stop()
        #endif
        isRecording = false
    }
}

#if os(iOS)
private enum SpeechControllerError: Error {
    case recognizerUnavailable
    case audioInputUnavailable
}

/// 独立于 `@MainActor` 的底层音频与语音识别控制器：
/// 在专属串行队列中管理 `AVAudioEngine` 与 `SFSpeechRecognitionTask`，所有 ObjC 回调零主线程隔离依赖。
private final class SpeechAudioController: @unchecked Sendable {
    private let queue = DispatchQueue(label: "io.cccc.companion.speech.engine")
    private var audioEngine: AVAudioEngine?
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var isActive = false

    static func requestSpeechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { status in
                continuation.resume(returning: status)
            }
        }
    }

    static func requestRecordPermission() async -> Bool {
        await AVAudioApplication.requestRecordPermission()
    }

    func start(
        locale: Locale,
        onUpdate: @escaping @Sendable (String?, String?, Bool) -> Void
    ) async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
            queue.async { [weak self] in
                guard let self else {
                    continuation.resume(throwing: SpeechControllerError.recognizerUnavailable)
                    return
                }
                self.stopLocked()

                guard let recognizer = (SFSpeechRecognizer(locale: locale) ?? SFSpeechRecognizer()),
                      recognizer.isAvailable
                else {
                    continuation.resume(throwing: SpeechControllerError.recognizerUnavailable)
                    return
                }

                let audioSession = AVAudioSession.sharedInstance()
                guard audioSession.isInputAvailable else {
                    continuation.resume(throwing: SpeechControllerError.audioInputUnavailable)
                    return
                }

                do {
                    try audioSession.setCategory(
                        .playAndRecord,
                        mode: .measurement,
                        options: [.duckOthers, .defaultToSpeaker, .allowBluetoothHFP]
                    )
                    try audioSession.setActive(true, options: [.notifyOthersOnDeactivation])

                    let engine = AVAudioEngine()
                    let request = SFSpeechAudioBufferRecognitionRequest()
                    request.shouldReportPartialResults = true

                    let inputNode = engine.inputNode
                    let outputFormat = inputNode.outputFormat(forBus: 0)
                    let inputFormat = inputNode.inputFormat(forBus: 0)
                    let validFormat: AVAudioFormat
                    if outputFormat.sampleRate > 0 && outputFormat.channelCount > 0 {
                        validFormat = outputFormat
                    } else if inputFormat.sampleRate > 0 && inputFormat.channelCount > 0 {
                        validFormat = inputFormat
                    } else {
                        try? audioSession.setActive(false, options: .notifyOthersOnDeactivation)
                        continuation.resume(throwing: SpeechControllerError.audioInputUnavailable)
                        return
                    }

                    inputNode.removeTap(onBus: 0)
                    inputNode.installTap(onBus: 0, bufferSize: 1024, format: validFormat) { buffer, _ in
                        request.append(buffer)
                    }

                    engine.prepare()
                    try engine.start()

                    self.audioEngine = engine
                    self.recognitionRequest = request
                    self.isActive = true

                    self.recognitionTask = recognizer.recognitionTask(with: request) { result, error in
                        let text = result?.bestTranscription.formattedString
                        let isFinal = result?.isFinal ?? false
                        let errText: String? = (error != nil && text == nil) ? error?.localizedDescription : nil
                        onUpdate(text, errText, error != nil || isFinal)
                    }

                    continuation.resume()
                } catch {
                    self.stopLocked()
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func stop() {
        queue.async { [weak self] in
            self?.stopLocked()
        }
    }

    private func stopLocked() {
        if let engine = audioEngine {
            if engine.isRunning {
                engine.stop()
            }
            engine.inputNode.removeTap(onBus: 0)
        }
        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        audioEngine = nil
        recognitionRequest = nil
        recognitionTask = nil
        if isActive {
            isActive = false
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }
}
#endif
