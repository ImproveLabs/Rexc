#if canImport(UIKit)
  import UIKit

  /// The view of a counter, which needs UIKit.
  @MainActor final class Counter {
    private let label = UILabel()

    init(goods: String) { label.text = goods }

    var text: String? { label.text }

    /// How big the text is, as UIKit lays it out.
    func size(within insets: UIEdgeInsets) -> CGSize {
      let size = label.intrinsicContentSize
      return CGSize(width: size.width + insets.left + insets.right, height: size.height + insets.top + insets.bottom)
    }

    static func centered(_ size: CGSize, in place: CGSize) -> UIEdgeInsets {
      let (x, y) = ((place.width - size.width) / 2, (place.height - size.height) / 2)
      return UIEdgeInsets(top: y, left: x, bottom: y, right: x)
    }

    #if targetEnvironment(macCatalyst)
      static var place: String { "Catalyst" }
    #elseif os(iOS)
      static var place: String { "a phone" }
    #endif
  }
#endif
