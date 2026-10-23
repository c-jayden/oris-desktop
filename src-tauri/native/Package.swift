// Public signing metadata only. This never reads credentials or opens UI.
import Foundation
import Security

@_cdecl("oris_package_signer")
func orisPackageSigner(_ rawPath: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
  let url = URL(fileURLWithPath: String(cString: rawPath))
  var code: SecStaticCode?
  guard SecStaticCodeCreateWithPath(url as CFURL, [], &code) == errSecSuccess,
    let code = code
  else { return strdup("{\"error\":\"signing_metadata_unavailable\"}") }
  var information: CFDictionary?
  guard
    SecCodeCopySigningInformation(
      code, SecCSFlags(rawValue: kSecCSSigningInformation), &information) == errSecSuccess,
    let information = information as? [String: Any]
  else {
    return strdup("{\"error\":\"signing_metadata_unavailable\"}")
  }
  let team = information[kSecCodeInfoTeamIdentifier as String] as? String
  let hash = (information[kSecCodeInfoUnique as String] as? Data)?.map {
    String(format: "%02x", $0)
  }.joined()
  let result: [String: Any] = [
    "team_id": team as Any? ?? NSNull(), "code_hash": hash as Any? ?? NSNull(),
  ]
  guard let data = try? JSONSerialization.data(withJSONObject: result),
    let value = String(data: data, encoding: .utf8)
  else { return nil }
  return strdup(value)
}
