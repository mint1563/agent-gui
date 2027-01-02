import config
from mandelbrot_calculator import calculate_mandelbrot
from image_generator import generate_image

def main():
    # 1. Read parameters from config.py
    try:
        width = config.WIDTH
        height = config.HEIGHT
        max_iterations = config.MAX_ITERATIONS
        xmin = config.XMIN
        xmax = config.XMAX
        ymin = config.YMIN
        ymax = config.YMAX
    except AttributeError as e:
        print(f"Error reading configuration: {e}")
        return

    # --- [Interface Validation Start] ---
    # Parameter Type Validation Check
    if not all(isinstance(v, (int, float)) for v in [width, height, max_iterations, xmin, xmax, ymin, ymax]):
        print("Configuration Error: All Mandelbrot parameters must be numeric.")
        return
    # --- [Interface Validation End] ---

    print("--- Starting Mandelbrot Set Generation ---")
    print(f"Parameters loaded: Resolution={width}x{height}, Max Iterations={max_iterations}")

    # 2. Call mandelbrot_calculator.py to get calculation data
    iteration_data = None # Initialize variable
    try:
        iteration_data = calculate_mandelbrot(
            width, height, max_iterations, xmin, xmax, ymin, ymax
        )
        # --- [Interface Validation Start] ---
        # Data Structure Validation Check (Ensuring iteration_data is usable)
        if iteration_data is None or not hasattr(iteration_data, '__len__'):
             raise TypeError("Calculation failed: Returned data structure is invalid or empty.")
        # --- [Interface Validation End] ---
        
        print("Calculation successful. Data received.")
    except ValueError as e:
        # Specific handling for numerical errors during calculation
        print(f"Error during calculation (Value Error): {e}")
        return
    except MemoryError as e:
        # Specific handling for resource exhaustion
        print(f"Error during calculation (Memory Error): Insufficient memory available. {e}")
        return
    except Exception as e:
        # Catching other unexpected exceptions
        print(f"An unexpected error occurred during calculation: {e}")
        return

    # 3. Call image_generator.py to generate and save the image
    output_filename = 'mandlebrot_output.png'
    try:
        generate_image(iteration_data, output_filename)
        print(f"Image generation successful. File saved as '{output_filename}'.")
    except IOError as e:
        # Specific handling for file read/write issues
        print(f"I/O Error during image generation: Cannot write to disk. Check permissions or path. Details: {e}")
    except OSError as e:
        # General OS-level errors (permissions, invalid paths)
        print(f"OS Error during image generation: System level issue encountered. Details: {e}")
    except TypeError as e:
        # Handling if iteration_data structure is incompatible with generator
        print(f"Interface Error: Data passed to image generator is of incorrect type or structure. Details: {e}")
    except Exception as e:
        # Fallback catch
        print(f"An unexpected error occurred during image generation: {e}")
        return

    # 4. Display final message
    print(f"\n曼デルブロ集合の画像ファイル '{output_filename}' が正常に出力されました。")

if __name__ == "__main__":
    main()