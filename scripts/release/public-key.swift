// Says which public key belongs to the private one on the standard input. Both in base64, as Sparkle has them.
import CryptoKit
import Foundation

guard let seed = readLine().flatMap({ Data(base64Encoded: $0) }), seed.count == 32,
      let key = try? Curve25519.Signing.PrivateKey(rawRepresentation: seed)
else {
    FileHandle.standardError.write(Data("The key has to be 32 bytes in base64.\n".utf8))
    exit(1)
}
print(key.publicKey.rawRepresentation.base64EncodedString())
