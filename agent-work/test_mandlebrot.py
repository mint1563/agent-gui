import pytest
from mandelbrot_calculator import calculate_mandlebrot

# Define standard parameters for testing
WIDTH = 10
HEIGHT = 10
X_MIN = -2.0
X_MAX = 1.0
Y_MIN = -1.5
Y_MAX = 1.5
MAX_ITERATIONS = 100

def test_known_inside_point():
    """Test a point clearly inside the Mandelbrot set (should take many iterations)."""
    # Test center point (-0.5 + 0i)
    # We simulate calculating only one pixel by setting width=1, height=1 and focusing on the center coordinate.
    # For simplicity in this unit test, we check if the iteration count is high (close to MAX_ITERATIONS).
    
    # Calculate a small region around the known interior point c = -0.5
    result_grid = calculate_mandlebrot(
        width=3, height=3, x_min=-0.6, x_max=-0.4, y_min=-0.1, y_max=0.1, max_iterations=MAX_ITERATIONS
    )
    
    # The center point corresponds to index [1][1]
    center_iteration = result_grid[1][1]
    
    # A point deep inside should not escape quickly
    assert center_iteration >= MAX_ITERATIONS * 0.8, f"Expected high iteration count for internal point, got {center_iteration}"

def test_known_outside_point():
    """Test a point clearly outside the Mandelbrot set (should escape quickly)."""
    # Test point c = 1.0 + 0i (far right)
    
    # Calculate a small region around the known exterior point c = 1.0
    result_grid = calculate_mandlebrot(
        width=3, height=3, x_min=0.9, x_max=1.1, y_min=-0.1, y_max=0.1, max_iterations=MAX_ITERATIONS
    )
    
    # The center point corresponds to index [1][1]
    center_iteration = result_grid[1][1]
    
    # An external point should escape very quickly (e.g., within 5 iterations)
    assert center_iteration < 10, f"Expected low iteration count for external point, got {center_iteration}"

def test_boundary_condition_zero_iterations():
    """Test a case where divergence is immediate or near-immediate."""
    # Test a point far away from the main body, e.g., c = 2.0 + 0i
    
    result_grid = calculate_mandlebrot(
        width=1, height=1, x_min=1.9, x_max=2.1, y_min=-0.1, y_max=0.1, max_iterations=MAX_ITERATIONS
    )
    
    # This point should diverge immediately (or in very few steps)
    iteration = result_grid[0][0]
    assert iteration <= 3, f"Expected extremely fast escape time, got {iteration}"