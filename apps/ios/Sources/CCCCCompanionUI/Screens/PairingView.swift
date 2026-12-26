import CCCCCompanionCore
import SwiftUI

#if os(iOS)
import AVFoundation
import UIKit
#endif

/// QR 扫码配对与手动粘贴配对页：
/// - 真机实时摄像头扫描 `#22` 配对二维码；
/// - 亦支持粘贴 JSON / `cccc://pair` 链接与填写 LAN 地址；
/// - 扫码解析后展示 Host 身份、公钥指纹和授予权限，确认后再签发 Ed25519 兑换。
public struct PairingView: View {
    @Bindable var store: CompanionStore
    let initialRawPayload: String?
    @Environment(\.dismiss) private var dismiss

    @State private var rawQRInput: String = ""
    @State private var parsedPayload: DevicePairingPayload?
    @State private var endpointString: String = ""
    @State private var hostDisplayName: String = ""
    @State private var deviceName: String = Self.defaultDeviceName()
    @State private var relayAuthToken: String = ""
    @State private var errorMessage: String?
    @State private var isSubmitting: Bool = false
    @State private var isScannerActive: Bool = true
    @FocusState private var isPayloadFocused: Bool

    #if os(iOS)
    @State private var cameraAuthStatus: AVAuthorizationStatus = AVCaptureDevice.authorizationStatus(for: .video)
    @Environment(\.openURL) private var openURL
    @Environment(\.scenePhase) private var scenePhase
    #endif

    private var hasHardwareCamera: Bool {
        #if os(iOS)
        AVCaptureDevice.default(for: .video) != nil
        #else
        false
        #endif
    }

    public init(store: CompanionStore, initialRawPayload: String? = nil) {
        self.store = store
        self.initialRawPayload = initialRawPayload
    }

    public var body: some View {
        let _ = store.language
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: CompanionTheme.Spacing.lg) {
                    if let payload = parsedPayload {
                        confirmationCard(for: payload)
                    } else {
                        scannerSection
                        manualPasteSection
                    }

                    if let errorMessage {
                        HStack(spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.caption)
                                .foregroundStyle(CompanionTheme.errorCrimson)
                            Text(errorMessage)
                                .font(.caption)
                                .foregroundStyle(CompanionTheme.errorCrimson)
                        }
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .fill(CompanionTheme.errorCrimson.opacity(0.08))
                        )
                    }
                }
                .padding(CompanionTheme.Spacing.md)
            }
            .scrollDismissesKeyboard(.interactively)
            .background(CompanionTheme.canvas.ignoresSafeArea())
            .navigationTitle(L10n.t("pairing.title"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.t("common.cancel")) { dismiss() }
                }
                ToolbarItemGroup(placement: .keyboard) {
                    Spacer()
                    Button(L10n.t("common.done")) {
                        isPayloadFocused = false
                    }
                }
                if parsedPayload != nil {
                    ToolbarItem(placement: .primaryAction) {
                        Button(L10n.t("pairing.rescan")) {
                            withAnimation(CompanionMotion.snappy) {
                                parsedPayload = nil
                                errorMessage = nil
                                isScannerActive = true
                            }
                        }
                    }
                }
            }
            .task {
                if let initial = initialRawPayload?.trimmingCharacters(in: .whitespacesAndNewlines),
                   !initial.isEmpty,
                   parsedPayload == nil
                {
                    rawQRInput = initial
                    handleRawPayload(initial)
                }
                #if os(iOS)
                await requestCameraAccessIfNeeded()
                #endif
            }
            #if os(iOS)
            .onChange(of: scenePhase) { _, newPhase in
                if newPhase == .active {
                    cameraAuthStatus = AVCaptureDevice.authorizationStatus(for: .video)
                }
            }
            #endif
        }
    }

    // MARK: - Scanner

    private var scannerSection: some View {
        ZStack {
            #if os(iOS)
            if !hasHardwareCamera {
                cameraUnavailablePlaceholder
            } else {
                switch cameraAuthStatus {
                case .authorized:
                    QRCodeScannerRepresentable(isRunning: $isScannerActive) { scanned in
                        handleRawPayload(scanned)
                    }
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .strokeBorder(Color.white.opacity(0.85), lineWidth: 2)
                        .frame(width: 196, height: 196)
                case .notDetermined:
                    cameraPermissionPlaceholder(isDenied: false)
                case .denied, .restricted:
                    cameraPermissionPlaceholder(isDenied: true)
                @unknown default:
                    cameraUnavailablePlaceholder
                }
            }
            #else
            cameraUnavailablePlaceholder
            #endif
        }
        .frame(height: hasHardwareCamera ? 260 : 168)
        .clipShape(RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
        )
    }

    #if os(iOS)
    private func requestCameraAccessIfNeeded() async {
        guard hasHardwareCamera else { return }
        let current = AVCaptureDevice.authorizationStatus(for: .video)
        cameraAuthStatus = current
        if current == .notDetermined {
            let granted = await AVCaptureDevice.requestAccess(for: .video)
            cameraAuthStatus = granted ? .authorized : AVCaptureDevice.authorizationStatus(for: .video)
        }
    }

    private func cameraPermissionPlaceholder(isDenied: Bool) -> some View {
        Rectangle()
            .fill(CompanionTheme.secondarySurface)
            .overlay {
                VStack(spacing: 10) {
                    Image(systemName: isDenied ? "camera.fill" : "qrcode.viewfinder")
                        .font(.system(size: 30, weight: .light))
                        .foregroundStyle(CompanionTheme.inkTertiary)
                    Text(L10n.t("pairing.camera_denied"))
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkSecondary)
                    Button {
                        if isDenied {
                            if let settingsURL = URL(string: UIApplication.openSettingsURLString) {
                                openURL(settingsURL)
                            }
                        } else {
                            Task { await requestCameraAccessIfNeeded() }
                        }
                    } label: {
                        Text(isDenied ? L10n.t("pairing.open_settings") : L10n.t("pairing.enable_camera"))
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(CompanionTheme.inkInverse)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 7)
                            .background(Capsule().fill(CompanionTheme.accentCharcoal))
                    }
                    .buttonStyle(TactileButtonStyle())
                }
            }
    }
    #endif

    private var cameraUnavailablePlaceholder: some View {
        Rectangle()
            .fill(CompanionTheme.secondarySurface)
            .overlay {
                VStack(spacing: 8) {
                    Image(systemName: "qrcode.viewfinder")
                        .font(.system(size: 34, weight: .light))
                        .foregroundStyle(CompanionTheme.inkTertiary)
                    Text(L10n.t("pairing.camera_unavailable"))
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(CompanionTheme.inkSecondary)
                }
            }
    }

    private var manualPasteSection: some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.sm) {
            HStack {
                Text(L10n.t("pairing.paste_heading"))
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                Spacer()
                #if os(iOS)
                PasteButton(payloadType: String.self) { items in
                    if let pasted = items.first,
                       !pasted.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    {
                        rawQRInput = pasted
                        handleRawPayload(pasted)
                    } else {
                        errorMessage = L10n.t("pairing.clipboard_empty")
                        CompanionHaptics.warning()
                    }
                }
                .labelStyle(.titleAndIcon)
                .buttonBorderShape(.capsule)
                .controlSize(.small)
                .tint(CompanionTheme.accentCharcoal)
                #endif
            }

            TextField(L10n.t("pairing.paste_placeholder"), text: $rawQRInput, axis: .vertical)
                .lineLimit(2...5)
                .font(.footnote.monospaced())
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
                .autocorrectionDisabled()
                .focused($isPayloadFocused)
                .padding(12)
                .background(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .fill(CompanionTheme.secondarySurface)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                )

            Button {
                isPayloadFocused = false
                handleRawPayload(rawQRInput)
            } label: {
                Text(L10n.t("common.continue"))
                    .font(.subheadline.weight(.semibold))
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 11)
                    .foregroundStyle(CompanionTheme.inkInverse)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(
                                rawQRInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                    ? CompanionTheme.inkTertiary.opacity(0.35)
                                    : CompanionTheme.accentCharcoal
                            )
                    )
            }
            .disabled(rawQRInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            .buttonStyle(TactileButtonStyle())
        }
    }

    // MARK: - Confirmation

    private func confirmationCard(for payload: DevicePairingPayload) -> some View {
        VStack(alignment: .leading, spacing: CompanionTheme.Spacing.md) {
            VStack(alignment: .leading, spacing: 10) {
                metaRow(label: L10n.t("pairing.host_id"), value: payload.hostId, monospaced: true)
                if !payload.hostPublicKey.isEmpty {
                    Divider().overlay(CompanionTheme.hairline)
                    metaRow(
                        label: L10n.t("pairing.host_key"),
                        value: truncatedFingerprint(payload.hostPublicKey),
                        monospaced: true
                    )
                }
                if let relayURL = payload.relayURL {
                    Divider().overlay(CompanionTheme.hairline)
                    metaRow(
                        label: L10n.t("transport.relay"),
                        value: relayURL.absoluteString,
                        monospaced: true
                    )
                }
                Divider().overlay(CompanionTheme.hairline)
                metaRow(
                    label: L10n.t("pairing.device_key"),
                    value: store.usesPerHostDeviceKeys
                        ? L10n.t("pairing.per_host_generated")
                        : store.loadDevicePublicKeyFingerprint(),
                    monospaced: !store.usesPerHostDeviceKeys
                )
                if let scopes = payload.scopes, !scopes.isEmpty {
                    Divider().overlay(CompanionTheme.hairline)
                    HStack {
                        Text(L10n.t("pairing.scopes"))
                            .font(.caption.weight(.medium))
                            .foregroundStyle(CompanionTheme.inkSecondary)
                        Spacer()
                        HStack(spacing: 6) {
                            ForEach(scopes) { scope in
                                Text(scope.displayName)
                                    .font(.caption2.weight(.semibold))
                                    .foregroundStyle(CompanionTheme.inkPrimary)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 3)
                                    .background(Capsule().fill(CompanionTheme.subtleFill))
                            }
                        }
                    }
                }
            }
            .padding(CompanionTheme.Spacing.md)
            .background(
                RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                    .fill(CompanionTheme.secondarySurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: CompanionTheme.Radius.card, style: .continuous)
                    .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
            )

            VStack(alignment: .leading, spacing: CompanionTheme.Spacing.xs) {
                Text(
                    payload.relayURL == nil
                        ? L10n.t("pairing.host_address")
                        : L10n.t("pairing.lan_address_optional")
                )
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                TextField(
                    payload.relayURL == nil
                        ? L10n.t("pairing.lan_address_placeholder")
                        : L10n.t("pairing.relay_only_placeholder"),
                    text: $endpointString
                )
                    .font(.subheadline.monospaced())
                    #if os(iOS)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    #endif
                    .autocorrectionDisabled()
                    .padding(11)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(CompanionTheme.secondarySurface)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                    )

                if payload.relayURL != nil || store.usesPerHostDeviceKeys {
                    Text(L10n.t("pairing.relay_token_label"))
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(CompanionTheme.inkSecondary)
                        .padding(.top, 4)
                    SecureField(L10n.t("pairing.relay_token_placeholder"), text: $relayAuthToken)
                        .font(.subheadline.monospaced())
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        #endif
                        .autocorrectionDisabled()
                        .padding(11)
                        .background(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .fill(CompanionTheme.secondarySurface)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                                .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                        )
                }

                Text(L10n.t("pairing.host_name"))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .padding(.top, 4)
                TextField(L10n.t("pairing.host_name_placeholder"), text: $hostDisplayName)
                    .font(.subheadline)
                    .padding(11)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(CompanionTheme.secondarySurface)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                    )

                Text(L10n.t("pairing.this_device"))
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(CompanionTheme.inkSecondary)
                    .padding(.top, 4)
                TextField(L10n.t("pairing.this_device_placeholder"), text: $deviceName)
                    .font(.subheadline)
                    .padding(11)
                    .background(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .fill(CompanionTheme.secondarySurface)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                            .strokeBorder(CompanionTheme.hairline, lineWidth: 0.75)
                    )
            }

            Button {
                submitPairing(payload)
            } label: {
                HStack(spacing: 8) {
                    if isSubmitting {
                        ProgressView().tint(CompanionTheme.inkInverse)
                    }
                    Text(isSubmitting ? L10n.t("pairing.submitting") : L10n.t("pairing.submit"))
                        .font(.body.weight(.semibold))
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 13)
                .foregroundStyle(CompanionTheme.inkInverse)
                .background(
                    RoundedRectangle(cornerRadius: CompanionTheme.Radius.control, style: .continuous)
                        .fill(CompanionTheme.accentCharcoal)
                )
            }
            .disabled(isSubmitting)
            .buttonStyle(TactileButtonStyle())
        }
    }

    private func metaRow(label: String, value: String, monospaced: Bool) -> some View {
        HStack {
            Text(label)
                .font(.caption.weight(.medium))
                .foregroundStyle(CompanionTheme.inkSecondary)
            Spacer()
            Text(value)
                .font(monospaced ? .caption.monospaced() : .caption)
                .foregroundStyle(CompanionTheme.inkPrimary)
                .lineLimit(1)
        }
    }

    private func handleRawPayload(_ raw: String) {
        errorMessage = nil
        do {
            let payload = try QRPairingParser.parse(raw)
            isPayloadFocused = false
            withAnimation(CompanionMotion.snappy) {
                parsedPayload = payload
                isScannerActive = false
                if let url = payload.baseURL {
                    endpointString = url.absoluteString
                }
                if hostDisplayName.isEmpty {
                    hostDisplayName = payload.hostLabel ?? payload.baseURL?.host ?? payload.relayURL?.host ?? ""
                }
            }
            CompanionHaptics.success()
        } catch {
            errorMessage = error.localizedDescription
            CompanionHaptics.warning()
        }
    }

    private func submitPairing(_ payload: DevicePairingPayload) {
        let trimmedEndpoint = endpointString.trimmingCharacters(in: .whitespacesAndNewlines)
        let overrideURL: URL?
        if trimmedEndpoint.isEmpty {
            guard payload.baseURL != nil || payload.relayURL != nil else {
                errorMessage = L10n.t("pairing.invalid_address")
                return
            }
            overrideURL = nil
        } else {
            guard let url = URL(string: trimmedEndpoint),
                  let scheme = url.scheme?.lowercased(),
                  scheme == "http" || scheme == "https"
            else {
                errorMessage = L10n.t("pairing.invalid_address")
                return
            }
            overrideURL = url
        }

        let trimmedRelayToken = relayAuthToken.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveRelayToken = trimmedRelayToken.isEmpty ? nil : trimmedRelayToken

        isSubmitting = true
        errorMessage = nil
        Task {
            defer { isSubmitting = false }
            do {
                _ = try await store.completePairing(
                    payload: payload,
                    endpoint: overrideURL,
                    hostDisplayName: hostDisplayName,
                    deviceName: deviceName.isEmpty ? Self.defaultDeviceName() : deviceName,
                    relayAuthToken: effectiveRelayToken
                )
                CompanionHaptics.success()
                dismiss()
            } catch {
                errorMessage = error.localizedDescription
                CompanionHaptics.warning()
            }
        }
    }

    private func truncatedFingerprint(_ key: String) -> String {
        guard key.count > 16 else { return key }
        return "\(key.prefix(8))…\(key.suffix(8))"
    }

    private static func defaultDeviceName() -> String {
        #if os(iOS)
        UIDevice.current.name
        #else
        "iPhone"
        #endif
    }
}

#if os(iOS)
/// 基于 AVFoundation 的轻量原生二维码扫描视图。
private struct QRCodeScannerRepresentable: UIViewRepresentable {
    @Binding var isRunning: Bool
    let onCodeScanned: @MainActor (String) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(onCodeScanned: onCodeScanned)
    }

    func makeUIView(context: Context) -> CameraPreviewView {
        let view = CameraPreviewView()
        context.coordinator.configure(in: view)
        return view
    }

    func updateUIView(_ uiView: CameraPreviewView, context: Context) {
        context.coordinator.setRunning(isRunning)
    }

    static func dismantleUIView(_ uiView: CameraPreviewView, coordinator: Coordinator) {
        coordinator.stopAndTeardown()
        uiView.previewLayer.session = nil
    }

    final class CameraPreviewView: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        var previewLayer: AVCaptureVideoPreviewLayer {
            layer as! AVCaptureVideoPreviewLayer
        }
    }

    final class Coordinator: NSObject, AVCaptureMetadataOutputObjectsDelegate, @unchecked Sendable {
        private let onCodeScanned: @MainActor (String) -> Void
        private let session = AVCaptureSession()
        private let sessionQueue = DispatchQueue(label: "io.cccc.companion.qr.scanner")
        private var isConfigured = false
        private var hasDeliveredCode = false

        init(onCodeScanned: @escaping @MainActor (String) -> Void) {
            self.onCodeScanned = onCodeScanned
        }

        @MainActor
        func configure(in view: CameraPreviewView) {
            view.backgroundColor = .secondarySystemBackground
            view.previewLayer.session = session
            view.previewLayer.videoGravity = .resizeAspectFill

            sessionQueue.async { [weak self] in
                guard let self, !self.isConfigured else { return }
                guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized,
                      let device = AVCaptureDevice.default(for: .video),
                      let input = try? AVCaptureDeviceInput(device: device),
                      self.session.canAddInput(input)
                else {
                    return
                }
                self.session.beginConfiguration()
                self.session.addInput(input)
                let output = AVCaptureMetadataOutput()
                if self.session.canAddOutput(output) {
                    self.session.addOutput(output)
                    output.setMetadataObjectsDelegate(self, queue: self.sessionQueue)
                    output.metadataObjectTypes = [.qr]
                }
                self.session.commitConfiguration()
                self.isConfigured = true
                self.session.startRunning()
            }
        }

        func setRunning(_ shouldRun: Bool) {
            sessionQueue.async { [weak self] in
                guard let self, self.isConfigured else { return }
                if shouldRun {
                    self.hasDeliveredCode = false
                    if !self.session.isRunning {
                        self.session.startRunning()
                    }
                } else if self.session.isRunning {
                    self.session.stopRunning()
                }
            }
        }

        func stopAndTeardown() {
            sessionQueue.async { [weak self] in
                guard let self else { return }
                if self.session.isRunning {
                    self.session.stopRunning()
                }
                self.session.beginConfiguration()
                for input in self.session.inputs {
                    self.session.removeInput(input)
                }
                for output in self.session.outputs {
                    self.session.removeOutput(output)
                }
                self.session.commitConfiguration()
                self.isConfigured = false
            }
        }

        func metadataOutput(
            _ output: AVCaptureMetadataOutput,
            didOutput metadataObjects: [AVMetadataObject],
            from connection: AVCaptureConnection
        ) {
            guard !hasDeliveredCode,
                  let readable = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
                  let value = readable.stringValue
            else { return }
            hasDeliveredCode = true
            if session.isRunning {
                session.stopRunning()
            }
            Task { @MainActor [onCodeScanned] in
                onCodeScanned(value)
            }
        }
    }
}
#endif
