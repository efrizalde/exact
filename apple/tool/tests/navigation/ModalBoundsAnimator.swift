import UIKit

final class InteractivePopAnimator: NSObject, UIViewControllerAnimatedTransitioning {
  func transitionDuration(using transitionContext: UIViewControllerContextTransitioning?)
    -> TimeInterval
  { 0.25 }
  func animateTransition(using transitionContext: UIViewControllerContextTransitioning) {
    guard let fromView = transitionContext.view(forKey: .from),
      let toView = transitionContext.view(forKey: .to)
    else {
      transitionContext.completeTransition(!transitionContext.transitionWasCancelled)
      return
    }
    let container = transitionContext.containerView
    container.insertSubview(toView, belowSubview: fromView)
    let width = container.bounds.width
    UIView.animate(
      withDuration: transitionDuration(using: transitionContext),
      animations: { fromView.frame.origin.x = width },
      completion: { _ in
        let completed = !transitionContext.transitionWasCancelled
        if !completed { fromView.frame.origin.x = 0 }
        transitionContext.completeTransition(completed)
      })
  }
}

extension SessionView {
  func navigationController(
    _ navigationController: UINavigationController,
    animationControllerFor operation: UINavigationController.Operation,
    from fromVC: UIViewController,
    to toVC: UIViewController
  ) -> UIViewControllerAnimatedTransitioning? {
    operation == .pop ? interactiveAnimator : nil
  }
  func navigationController(
    _ navigationController: UINavigationController,
    interactionControllerFor animationController: UIViewControllerAnimatedTransitioning
  ) -> UIViewControllerInteractiveTransitioning? {
    interactiveDriver
  }
}
