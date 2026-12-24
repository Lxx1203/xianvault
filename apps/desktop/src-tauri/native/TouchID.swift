import CryptoKit
import Foundation
import LocalAuthentication
import Security

private typealias DeviceKey = SecureEnclave.P256.KeyAgreement.PrivateKey
private let handleLimit = 16 * 1024
private let keySize = 32

// 只把状态码交给 Rust，避免系统错误详情或密钥材料进入日志和界面。
private enum Failure: Int32, Error {
    case unavailable = -1
    case cancelled = -2
    case rejected = -3
    case invalidHandle = -4
}

private func canAuthenticate(_ context: LAContext) -> Bool {
    SecureEnclave.isAvailable
        && context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        && context.biometryType == .touchID
}

@_cdecl("xianvault_touch_id_available")
public func touchIDAvailable() -> Int32 {
    autoreleasepool {
        let context = LAContext()
        defer { context.invalidate() }
        return canAuthenticate(context) ? 1 : 0
    }
}

// LA 在自己的队列上回调一次。调用方在后台线程等待，信号发出后才读结果。
// 回调不持有 Rust 的缓冲区。
private final class FingerprintReply: @unchecked Sendable {
    private let ready = DispatchSemaphore(value: 0)
    private var failure: Failure?

    func verify(_ context: LAContext, reason: String) throws {
        guard canAuthenticate(context) else { throw Failure.unavailable }
        context.touchIDAuthenticationAllowableReuseDuration = 0
        context.localizedFallbackTitle = ""
        context.localizedReason = reason
        context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason) {
            success, error in
            if !success {
                switch (error as? LAError)?.code {
                case .userCancel, .userFallback, .appCancel, .systemCancel:
                    self.failure = .cancelled
                case .authenticationFailed:
                    self.failure = .rejected
                default:
                    self.failure = .unavailable
                }
            }
            self.ready.signal()
        }
        ready.wait()
        if let failure { throw failure }
        // 本次验证的上下文只用于紧接着的安全隔区操作，禁止额外弹窗或密码回退。
        context.interactionNotAllowed = true
    }
}

// v1：版本 (1) | 安全隔区数据长度 (2, 大端) | X9.63 对端公钥 (65) | 不透明数据。
private struct Handle {
    private static let headerSize = 3 + 65
    let bytes: Data
    let peer: P256.KeyAgreement.PublicKey
    var representation: Data { Data(bytes.dropFirst(Self.headerSize)) }

    init(device: DeviceKey) throws {
        let blob = device.dataRepresentation
        guard !blob.isEmpty, blob.count <= handleLimit - Self.headerSize else {
            throw Failure.unavailable
        }
        // 只取一次性密钥对的公钥。两次协商都必须由安全隔区执行。
        peer = P256.KeyAgreement.PrivateKey(compactRepresentable: false).publicKey
        bytes = Data([1, UInt8(blob.count >> 8), UInt8(blob.count & 255)])
            + peer.x963Representation + blob
    }

    init(bytes: Data) throws {
        guard bytes.count > Self.headerSize, bytes.count <= handleLimit, bytes[0] == 1,
              Int(bytes[1]) * 256 + Int(bytes[2]) == bytes.count - Self.headerSize,
              let peer = try? P256.KeyAgreement.PublicKey(
                  x963Representation: bytes[3..<Self.headerSize]
              ) else { throw Failure.invalidHandle }
        self.bytes = bytes
        self.peer = peer
    }

    func deriveKey(with device: DeviceKey, into output: UnsafeMutablePointer<UInt8>) throws {
        let secret = try device.sharedSecretFromKeyAgreement(with: peer)
        let key = secret.hkdfDerivedSymmetricKey(
            using: SHA256.self, salt: bytes,
            sharedInfo: Data("app.xianvault.desktop/touch-id/wrapping-key/v1".utf8),
            outputByteCount: keySize
        )
        key.withUnsafeBytes {
            UnsafeMutableRawBufferPointer(start: output, count: keySize).copyMemory(from: $0)
        }
    }
}

@_cdecl("xianvault_touch_id_enroll")
public func touchIDEnroll(
    _ handle: UnsafeMutablePointer<UInt8>?, _ capacity: UInt,
    _ key: UnsafeMutablePointer<UInt8>?, _ keyLength: UInt
) -> Int32 {
    guard let handle, capacity == handleLimit, let key, keyLength == keySize else {
        return Failure.unavailable.rawValue
    }
    return autoreleasepool {
        let context = LAContext()
        defer { context.invalidate() }
        do {
            try FingerprintReply().verify(context, reason: "验证指纹，为此密码库启用触控 ID")
            guard let access = SecAccessControlCreateWithFlags(
                nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                [.privateKeyUsage, .biometryCurrentSet], nil
            ) else { throw Failure.unavailable }
            let device = try DeviceKey(
                compactRepresentable: false, accessControl: access, authenticationContext: context
            )
            let enrolled = try Handle(device: device)
            guard enrolled.bytes.count <= capacity else { throw Failure.unavailable }
            try enrolled.deriveKey(with: device, into: key)
            enrolled.bytes.copyBytes(to: handle, count: enrolled.bytes.count)
            return Int32(enrolled.bytes.count)
        } catch let failure as Failure {
            return failure.rawValue
        } catch {
            return Failure.unavailable.rawValue
        }
    }
}

@_cdecl("xianvault_touch_id_authenticate")
public func touchIDAuthenticate(
    _ handle: UnsafePointer<UInt8>?, _ count: UInt,
    _ key: UnsafeMutablePointer<UInt8>?, _ keyLength: UInt
) -> Int32 {
    guard let handle, count > 0, count <= handleLimit, let key, keyLength == keySize else {
        return Failure.invalidHandle.rawValue
    }
    return autoreleasepool {
        let context = LAContext()
        defer { context.invalidate() }
        do {
            let enrolled = try Handle(bytes: Data(bytes: handle, count: Int(count)))
            try FingerprintReply().verify(context, reason: "验证指纹，解锁此密码库")
            let device = try DeviceKey(
                dataRepresentation: enrolled.representation, authenticationContext: context
            )
            try enrolled.deriveKey(with: device, into: key)
            return 0
        } catch let failure as Failure {
            return failure.rawValue
        } catch {
            return Failure.invalidHandle.rawValue
        }
    }
}
