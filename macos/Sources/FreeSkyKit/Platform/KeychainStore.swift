import Foundation
import Security

public protocol SecretStorage: Sendable {
    func get(name: String) async throws -> String?
    func set(name: String, value: String) async throws
    func delete(name: String) async throws
}

/// In-memory credential store used in unit tests and demo mode so the owner's Keychain is never touched.
public actor InMemorySecretStore: SecretStorage {
    private var storage: [String: String] = [:]

    public init(initial: [String: String] = [:]) {
        self.storage = initial
    }

    public func get(name: String) async throws -> String? {
        storage[name]
    }

    public func set(name: String, value: String) async throws {
        storage[name] = value
    }

    public func delete(name: String) async throws {
        storage.removeValue(forKey: name)
    }
}

/// macOS Keychain implementation. Never logs secret values. Compiled here; not executed in unit tests.
public final class KeychainSecretStore: SecretStorage, Sendable {
    public let service: String

    public init(service: String = "io.github.freesky.FreeSky") {
        self.service = service
    }

    public func get(name: String) async throws -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: name,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw PlatformError.failed(message: "Could not read credential from Keychain (status \(status)).")
        }
        guard let data = result as? Data, let value = String(data: data, encoding: .utf8) else {
            throw PlatformError.failed(message: "Stored Keychain entry is not valid UTF-8 text.")
        }
        return value
    }

    public func set(name: String, value: String) async throws {
        guard let encoded = value.data(using: .utf8) else {
            throw PlatformError.failed(message: "Could not encode credential as UTF-8.")
        }
        let baseQuery: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: name,
        ]
        var addQuery = baseQuery
        addQuery[kSecValueData as String] = encoded
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlocked

        let addStatus = SecItemAdd(addQuery as CFDictionary, nil)
        if addStatus == errSecDuplicateItem {
            let updateAttributes: [String: Any] = [kSecValueData as String: encoded]
            let updateStatus = SecItemUpdate(baseQuery as CFDictionary, updateAttributes as CFDictionary)
            guard updateStatus == errSecSuccess else {
                throw PlatformError.failed(message: "Could not update credential in Keychain (status \(updateStatus)).")
            }
            return
        }
        guard addStatus == errSecSuccess else {
            throw PlatformError.failed(message: "Could not save credential in Keychain (status \(addStatus)).")
        }
    }

    public func delete(name: String) async throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: name,
        ]
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw PlatformError.failed(message: "Could not delete credential from Keychain (status \(status)).")
        }
    }
}
